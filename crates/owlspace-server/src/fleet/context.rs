//! Browser authorization for context shared across an Organization.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use owlspace_types::memory::MemoryScope;
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::auth::{AuthError, AuthService, Result};
use crate::authority::{
    AuthorityError, AuthorityLimits, AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole,
    WorkspaceAction, WorkspaceScope, lock_personal_member, share_workspace_admission,
};
use crate::{instructions, memory, skills};

#[derive(Clone, Copy, Deserialize)]
pub(super) struct ContextTarget {
    pub org: Uuid,
    pub workspace: Option<Uuid>,
}

impl ContextTarget {
    pub(super) fn workspace(self) -> Option<WorkspaceScope> {
        self.workspace.map(|workspace_id| WorkspaceScope {
            organization_id: self.org,
            workspace_id,
        })
    }

    pub(super) async fn read_as(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
    ) -> Result<()> {
        let authorizer = auth.authority().authorizer();
        if let Some(scope) = self.workspace() {
            authorizer
                .workspace(tx, caller, scope, WorkspaceAction::Read)
                .await?;
        } else {
            authorizer
                .organization(tx, caller, self.org, OrgAction::Discover)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn write_as(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        level: MemoryScope,
    ) -> Result<(InviteScope, AuthorizedHuman)> {
        let (scope, actor, _) = self.fenced_write(auth, tx, caller, level, false).await?;
        Ok((scope, actor))
    }

    pub(super) async fn write_with_limits(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        level: MemoryScope,
    ) -> Result<(InviteScope, AuthorizedHuman, AuthorityLimits)> {
        let (scope, actor, limits) = self.fenced_write(auth, tx, caller, level, true).await?;
        Ok((scope, actor, limits.expect("requested namespace limits")))
    }

    async fn fenced_write(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        level: MemoryScope,
        load_limits: bool,
    ) -> Result<(InviteScope, AuthorizedHuman, Option<AuthorityLimits>)> {
        let authority = auth.authority();
        if level == MemoryScope::Organization {
            authority.lock_org_exclusive(tx, self.org).await?;
        } else {
            authority.lock_org_shared(tx, self.org).await?;
        }
        let actor = authority
            .authorizer()
            .organization(tx, caller, self.org, OrgAction::Discover)
            .await?;
        let minimum = if level == MemoryScope::Organization {
            OrgRole::Admin
        } else {
            OrgRole::Member
        };
        if actor.organization_role < minimum {
            return Err(AuthorityError::Denied.into());
        }
        let limits = if load_limits {
            Some(authority.limits(tx, self.org).await?)
        } else {
            None
        };
        if level == MemoryScope::Workspace {
            let scope = self.workspace().ok_or(AuthError::NotFound)?;
            let actor = auth
                .lock_write_workspace(tx, caller, scope, WorkspaceAction::Write)
                .await?;
            return Ok((InviteScope::Workspace(scope), actor, limits));
        }
        if level == MemoryScope::Personal {
            lock_personal_member(tx, self.org, caller.account_id).await?;
        }
        self.read_as(auth, tx, caller).await?;
        authority.check_write_access(tx, self.org).await?;
        Ok((InviteScope::Organization(self.org), actor, limits))
    }

    pub(super) async fn check_write_as(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        level: MemoryScope,
    ) -> Result<(InviteScope, AuthorizedHuman)> {
        if level == MemoryScope::Workspace {
            let scope = self.workspace().ok_or(AuthError::NotFound)?;
            let actor = auth
                .authority()
                .authorizer()
                .workspace(tx, caller, scope, WorkspaceAction::Write)
                .await?;
            if actor.organization_role < OrgRole::Member {
                return Err(AuthorityError::Denied.into());
            }
            auth.authority().check_write_access(tx, self.org).await?;
            return Ok((InviteScope::Workspace(scope), actor));
        }
        self.read_as(auth, tx, caller).await?;
        let actor = auth
            .authority()
            .authorizer()
            .organization(tx, caller, self.org, OrgAction::Discover)
            .await?;
        let minimum = if level == MemoryScope::Organization {
            OrgRole::Admin
        } else {
            OrgRole::Member
        };
        if actor.organization_role < minimum {
            return Err(AuthorityError::Denied.into());
        }
        auth.authority().check_write_access(tx, self.org).await?;
        Ok((InviteScope::Organization(self.org), actor))
    }

    pub(super) async fn write_connector_as(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        level: MemoryScope,
    ) -> Result<(InviteScope, AuthorizedHuman)> {
        if level == MemoryScope::Organization {
            return self.write_as(auth, tx, caller, level).await;
        }
        auth.authority().ensure_org_active(tx, self.org).await?;
        if level == MemoryScope::Personal {
            lock_personal_member(tx, self.org, caller.account_id).await?;
        }
        if let Some(workspace) = self.workspace() {
            share_workspace_admission(tx, workspace).await?;
        }
        self.check_write_as(auth, tx, caller, level).await
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ContextHttpError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Instruction(#[from] instructions::Error),
    #[error(transparent)]
    Memory(#[from] memory::Error),
    #[error(transparent)]
    Skill(#[from] skills::Error),
    #[error(
        "an update requires expected_file_id and expected_revision together; creation accepts neither"
    )]
    ConflictingPreconditions,
}

impl IntoResponse for ContextHttpError {
    fn into_response(self) -> Response {
        use instructions::Error as Instruction;
        use memory::Error as Memory;
        use skills::Error as Skill;

        let (status, code) = match self {
            Self::Auth(error) => return error.into_response(),
            Self::Instruction(Instruction::Database(error))
            | Self::Memory(Memory::Database(error))
            | Self::Skill(Skill::Database(error)) => return AuthError::from(error).into_response(),
            Self::Instruction(Instruction::NotFound) | Self::Memory(Memory::NotFound) => {
                (StatusCode::NOT_FOUND, "not_found")
            }
            Self::Instruction(Instruction::Revision)
            | Self::Memory(Memory::Revision)
            | Self::Skill(Skill::Revision) => (StatusCode::CONFLICT, "revision_conflict"),
            Self::Instruction(Instruction::Full) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "instruction_full")
            }
            Self::Instruction(_) => (StatusCode::BAD_REQUEST, "invalid_instruction"),
            Self::Memory(Memory::Forbidden) => (StatusCode::FORBIDDEN, "forbidden"),
            Self::Memory(Memory::Exists) => (StatusCode::CONFLICT, "memory_exists"),
            Self::Memory(Memory::Full) => (StatusCode::CONFLICT, "memory_full"),
            Self::Memory(_) | Self::ConflictingPreconditions => {
                (StatusCode::BAD_REQUEST, "invalid_memory_file")
            }
            Self::Skill(Skill::NotFound) => (StatusCode::NOT_FOUND, "skill_not_found"),
            Self::Skill(Skill::Exists) => (StatusCode::CONFLICT, "skill_slug_exists"),
            Self::Skill(Skill::Full) => (StatusCode::CONFLICT, "skill_scope_full"),
            Self::Skill(_) => (StatusCode::BAD_REQUEST, "invalid_skill"),
        };
        (
            status,
            Json(serde_json::json!({"code": code, "message": self.to_string()})),
        )
            .into_response()
    }
}

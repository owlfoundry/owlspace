//! Browser authorization for context shared across an Organization.

use owlspace_types::memory::MemoryScope;
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{AuthError, AuthService, Result, VerifiedSession, check_text};
use crate::authority::{
    AuthorityError, AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole, WorkspaceAction,
    WorkspaceScope,
    records::{AuditOutcome, audit},
};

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
        if level == MemoryScope::Workspace {
            let scope = self.workspace().ok_or(AuthError::NotFound)?;
            let actor = auth
                .lock_write_workspace(tx, caller, scope, WorkspaceAction::Write)
                .await?;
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

    pub(super) async fn fence(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
    ) -> Result<HumanCaller> {
        auth.fence_organization(tx, session, self.org, OrgRole::Member)
            .await
    }
}

impl AuthService {
    pub(super) async fn context_instructions(
        &self,
        session: &VerifiedSession,
        target: ContextTarget,
        personal: bool,
    ) -> Result<String> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        target.read_as(self, &mut tx, caller).await?;
        let text = if personal {
            crate::memory::personal_instructions(&mut tx, target.org, caller.account_id).await?
        } else {
            crate::memory::organization_instructions(&mut tx, target.org).await?
        };
        tx.commit().await?;
        Ok(text)
    }

    pub(super) async fn set_context_instructions(
        &self,
        session: &VerifiedSession,
        target: ContextTarget,
        personal: bool,
        text: &str,
    ) -> Result<()> {
        check_text(text, if personal { 32_000 } else { 16_000 }, true)?;
        let mut tx = self.begin().await?;
        let caller = target.fence(self, &mut tx, session).await?;
        let level = if personal {
            MemoryScope::Personal
        } else {
            MemoryScope::Organization
        };
        let (scope, actor) = target.write_as(self, &mut tx, caller, level).await?;
        let (operation, id) = if personal {
            sqlx::query(
                "INSERT INTO personal_instructions (organization_id, account_id, instructions)
                VALUES ($1, $2, $3) ON CONFLICT (organization_id, account_id)
                DO UPDATE SET instructions = EXCLUDED.instructions, updated_at = clock_timestamp()",
            )
            .bind(target.org)
            .bind(caller.account_id)
            .bind(text)
            .execute(&mut *tx)
            .await?;
            ("organization.personal_instructions.set", caller.account_id)
        } else {
            sqlx::query(
                "INSERT INTO organization_instructions (organization_id, instructions)
                VALUES ($1, $2) ON CONFLICT (organization_id)
                DO UPDATE SET instructions = EXCLUDED.instructions, updated_at = clock_timestamp()",
            )
            .bind(target.org)
            .bind(text)
            .execute(&mut *tx)
            .await?;
            ("organization.instructions.set", target.org)
        };
        audit(&mut tx, scope, actor, id, AuditOutcome::Fleet(operation)).await?;
        tx.commit().await?;
        Ok(())
    }
}

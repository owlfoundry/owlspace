//! Browser authorization for context shared across an Organization.

use owlspace_types::memory::MemoryScope;
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{AuthError, AuthService, Result, VerifiedSession};
use crate::authority::{
    AuthorityError, AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole, WorkspaceAction,
    WorkspaceScope,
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
        self.check_write_as(auth, tx, caller, level).await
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

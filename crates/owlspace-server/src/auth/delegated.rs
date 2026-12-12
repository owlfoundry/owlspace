use std::collections::BTreeMap;

use sqlx::{Postgres, Transaction, types::Json};
use uuid::Uuid;

use super::{AuthError, AuthService, Result, Secret, matches_digest, oauth, pat};
use crate::authority::{
    AuthorityError, AuthorizedHuman, DefaultAccess, OrgRole, WorkspaceAction, WorkspaceAdmission,
    WorkspaceRole, WorkspaceScope, lock_accounts, lock_workspace, workspace_authority_sql,
};

/// The trusted adapter where a delegated Bearer credential was presented.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BearerSurface {
    Machine,
    Mcp,
}

impl AuthService {
    /// Admits a delegated Bearer credential and fences writes on the service transaction.
    ///
    /// # Errors
    /// Rejects invalid credentials or insufficient current scope or authority.
    pub async fn authorize_bearer(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: BearerSurface,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let admission = self
            .delegated_identity(tx, bearer, surface, scope, action)
            .await?;
        match action {
            WorkspaceAction::Read | WorkspaceAction::Discover => Ok(admission),
            WorkspaceAction::Write | WorkspaceAction::AutomationWrite => {
                lock_accounts(tx, &[admission.account_id]).await?;
                self.authority.lock_org(tx, scope.organization_id).await?;
                let quota = self
                    .authority
                    .check_write_access(tx, scope.organization_id)
                    .await;
                let locked = lock_workspace(tx, scope).await;
                let human = self
                    .delegated_identity(tx, bearer, surface, scope, action)
                    .await?;
                locked?;
                quota?;
                Ok(human)
            }
            _ => Err(AuthorityError::Denied.into()),
        }
    }

    // Application service writers use this both before and after acquiring their own locks.
    pub(crate) async fn delegated_identity(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: BearerSurface,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        self.load_delegated(tx, bearer, surface, scope)
            .await?
            .authorize(action)
    }

    pub(crate) async fn delegated_channel_reader(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: BearerSurface,
        scope: WorkspaceScope,
    ) -> Result<(Uuid, WorkspaceAdmission, bool)> {
        let row = self.load_delegated(tx, bearer, surface, scope).await?;
        row.authorize(WorkspaceAction::Read)?;
        Ok((
            row.account_id,
            row.workspace()?,
            row.authorize(WorkspaceAction::Write).is_ok(),
        ))
    }

    async fn load_delegated(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: BearerSurface,
        scope: WorkspaceScope,
    ) -> Result<DelegatedAdmission> {
        let (secret, selector, sql) =
            if surface == BearerSurface::Mcp && bearer.starts_with(oauth::ACCESS_PREFIX) {
                (
                    Secret::parse(bearer, oauth::ACCESS_PREFIX)?,
                    self.mcp_resource(),
                    OAUTH_ADMISSION,
                )
            } else {
                let (surface, secret) = pat::pat_secret(bearer, surface)?;
                (secret, pat::surface_text(surface).into(), PAT_ADMISSION)
            };
        // Credential validity and Workspace authority share the same statement snapshot.
        let row: DelegatedAdmission = sqlx::query_as(sql)
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(secret.id)
            .bind(self.authority.authorizer().single_organization())
            .bind(selector)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(AuthError::Unauthorized)?;
        if !matches_digest(&row.verifier, &secret.verifier()) {
            return Err(AuthError::Unauthorized);
        }
        Ok(row)
    }
}

const PAT_ADMISSION: &str = concat!(
    "SELECT pat.account_id, pat.verifier, binding.scope, authority.* FROM personal_access_tokens pat
     LEFT JOIN personal_access_token_workspaces binding ON (binding.organization_id, binding.token_id) = (pat.organization_id, pat.id) AND binding.workspace_id = $2
     LEFT JOIN LATERAL (", workspace_authority_sql!("pat.account_id", "$4"), ") authority ON true
     WHERE pat.organization_id = $1 AND pat.id = $3 AND pat.surface = $5
     AND pat.revoked_at IS NULL AND (pat.expires_at IS NULL OR pat.expires_at > clock_timestamp())"
);
const OAUTH_ADMISSION: &str = concat!(
    "SELECT g.account_id, t.verifier, binding.scope, authority.* FROM oauth_tokens t
     JOIN oauth_grants g ON (g.organization_id, g.id) = (t.organization_id, t.grant_id)
     LEFT JOIN oauth_grant_workspaces binding ON (binding.organization_id, binding.grant_id) = (g.organization_id, g.id) AND binding.workspace_id = $2
     LEFT JOIN LATERAL (", workspace_authority_sql!("g.account_id", "$4"), ") authority ON true
     WHERE t.organization_id = $1 AND t.id = $3 AND t.kind = 'access' AND g.resource = $5
       AND t.revoked_at IS NULL AND t.expires_at > clock_timestamp()
       AND g.revoked_at IS NULL AND g.expires_at > clock_timestamp()"
);

#[derive(sqlx::FromRow)]
struct DelegatedAdmission {
    account_id: Uuid,
    verifier: Vec<u8>,
    scope: Option<String>,
    principal_id: Option<Uuid>,
    workspace_role: Option<WorkspaceRole>,
    org_role: Option<OrgRole>,
    active: Option<bool>,
    default_access: Option<DefaultAccess>,
}

impl DelegatedAdmission {
    fn authorize(&self, action: WorkspaceAction) -> Result<AuthorizedHuman> {
        let scope = self.scope.as_deref().ok_or(AuthorityError::Denied)?;
        match action {
            WorkspaceAction::Read | WorkspaceAction::Discover | WorkspaceAction::FileRead => {}
            WorkspaceAction::Write
            | WorkspaceAction::FileWrite
            | WorkspaceAction::AutomationWrite
                if scope == "write" => {}
            _ => return Err(AuthorityError::Denied.into()),
        }
        Ok(self.workspace()?.authorize(self.account_id, action)?)
    }

    fn workspace(&self) -> Result<WorkspaceAdmission> {
        Ok(WorkspaceAdmission {
            principal_id: self.principal_id,
            workspace_role: self.workspace_role,
            org_role: self.org_role.ok_or(AuthorityError::Denied)?,
            active: self.active.ok_or(AuthorityError::Denied)?,
            default_access: self.default_access.ok_or(AuthorityError::Denied)?,
        })
    }
}

/// A per-request MCP credential. Domain reads reauthorize this credential in their snapshot.
#[derive(Clone)]
pub(crate) struct McpCaller {
    pub credential_id: Uuid,
    pub organization_id: Uuid,
    pub workspaces: BTreeMap<Uuid, String>,
    pub is_agent: bool,
    pub token: crate::config::SecretValue,
}

pub(crate) enum McpPrincipal {
    Human(AuthorizedHuman),
    Agent(super::AgentAuthority),
}

impl McpCaller {
    pub async fn read_workspace(
        &self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        workspace_id: Uuid,
    ) -> Result<(WorkspaceScope, McpPrincipal)> {
        self.workspace_in_snapshot(auth, tx, workspace_id, WorkspaceAction::Read)
            .await
    }

    pub(crate) async fn workspace_in_snapshot(
        &self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        workspace_id: Uuid,
        action: WorkspaceAction,
    ) -> Result<(WorkspaceScope, McpPrincipal)> {
        if !self.workspaces.contains_key(&workspace_id) {
            return Err(AuthError::NotFound);
        }
        let scope = WorkspaceScope {
            organization_id: self.organization_id,
            workspace_id,
        };
        let token = self.token.expose();
        let principal = if self.is_agent {
            McpPrincipal::Agent(auth.agent_identity(tx, token, scope, action).await?)
        } else {
            McpPrincipal::Human(
                auth.delegated_identity(tx, token, BearerSurface::Mcp, scope, action)
                    .await?,
            )
        };
        Ok((scope, principal))
    }
}

impl AuthService {
    pub(crate) async fn authenticate_mcp(&self, token: &str) -> Result<McpCaller> {
        use super::fleet::agents::AGENT_PREFIX;
        let mut tx = self.begin_read().await?;
        let (credential_id, organization_id, workspaces, is_agent) = if token
            .starts_with(AGENT_PREFIX)
        {
            let secret = Secret::parse(token, AGENT_PREFIX)?;
            let scope = self.agent_credential_scope(&mut tx, &secret).await?;
            (
                secret.id,
                scope.organization_id,
                BTreeMap::from([(scope.workspace_id, "agent".into())]),
                true,
            )
        } else {
            // Admission uses the credential's own scope. A valid token used against a
            // different Workspace fails authorization inside the operation, not OAuth discovery.
            let (secret, row) = if token.starts_with(oauth::ACCESS_PREFIX) {
                let secret = Secret::parse(token, oauth::ACCESS_PREFIX)?;
                let row = sqlx::query_as::<_, (Uuid, Vec<u8>, Json<BTreeMap<Uuid, String>>)>(
                    "SELECT g.organization_id, t.verifier, COALESCE((SELECT jsonb_object_agg(workspace_id, scope)
                     FROM oauth_grant_workspaces w WHERE (w.organization_id, w.grant_id) = (g.organization_id, g.id)), '{}'::jsonb)
                     FROM oauth_tokens t JOIN oauth_grants g ON (g.organization_id, g.id) = (t.organization_id, t.grant_id)
                     WHERE t.id = $1 AND t.kind = 'access' AND g.resource = $2
                       AND t.revoked_at IS NULL AND t.expires_at > clock_timestamp()
                       AND g.revoked_at IS NULL AND g.expires_at > clock_timestamp()",
                )
                .bind(secret.id).bind(self.mcp_resource()).fetch_optional(&mut *tx).await?;
                (secret, row)
            } else {
                let (surface, secret) = pat::pat_secret(token, BearerSurface::Mcp)?;
                let row = sqlx::query_as::<_, (Uuid, Vec<u8>, Json<BTreeMap<Uuid, String>>)>(
                    "SELECT p.organization_id, p.verifier, COALESCE((SELECT jsonb_object_agg(workspace_id, scope)
                     FROM personal_access_token_workspaces w WHERE (w.organization_id, w.token_id) = (p.organization_id, p.id)), '{}'::jsonb)
                     FROM personal_access_tokens p WHERE p.id = $1 AND p.surface = $2
                       AND p.revoked_at IS NULL AND (p.expires_at IS NULL OR p.expires_at > clock_timestamp())",
                )
                .bind(secret.id).bind(pat::surface_text(surface)).fetch_optional(&mut *tx).await?;
                (secret, row)
            };
            let (organization_id, verifier, Json(workspaces)) =
                row.ok_or(AuthError::Unauthorized)?;
            if !matches_digest(&verifier, &secret.verifier()) {
                return Err(AuthError::Unauthorized);
            }
            (secret.id, organization_id, workspaces, false)
        };
        tx.commit().await?;
        Ok(McpCaller {
            credential_id,
            organization_id,
            workspaces,
            is_agent,
            token: crate::config::SecretValue::new(token.to_owned()),
        })
    }
}

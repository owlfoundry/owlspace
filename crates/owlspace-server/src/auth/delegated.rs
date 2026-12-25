use std::collections::BTreeMap;

use owlspace_types::memory::MemoryScope;
use sqlx::{Postgres, Transaction, types::Json};
use uuid::Uuid;

use super::{AuthError, AuthService, Result, Secret, matches_digest, oauth, pat};
use crate::authority::{
    AuthorityError, AuthorizedHuman, DefaultAccess, OrgRole, WorkspaceAction, WorkspaceAdmission,
    WorkspaceRole, WorkspaceScope, lock_accounts, lock_personal_member, lock_workspace,
    share_workspace_admission, workspace_authority_sql,
};

/// The trusted adapter where a delegated Bearer credential was presented.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BearerSurface {
    Machine,
    Mcp,
}

impl AuthService {
    /// Check Workspace Write eligibility on the supplied read-only snapshot, including
    /// the live delegated credential's Workspace scope and the account's authority.
    /// Use [`Self::authorize_bearer`] for mutations.
    ///
    /// # Errors
    /// Rejects stale credentials or insufficient current scope or authority.
    pub async fn bearer_workspace_write_eligibility(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: BearerSurface,
        scope: WorkspaceScope,
    ) -> Result<AuthorizedHuman> {
        self.delegated_identity(tx, bearer, surface, scope, WorkspaceAction::Write)
            .await
    }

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
                self.authority
                    .lock_org_exclusive(tx, scope.organization_id)
                    .await?;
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

    pub(crate) async fn authorize_context_bearer(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
        action: WorkspaceAction,
        level: MemoryScope,
    ) -> Result<AuthorizedHuman> {
        let admission = self
            .delegated_identity(tx, bearer, BearerSurface::Mcp, scope, action)
            .await?;
        if action == WorkspaceAction::Read {
            return Ok(admission);
        }
        lock_accounts(tx, &[admission.account_id]).await?;
        if level == MemoryScope::Organization {
            self.authority
                .lock_org_exclusive(tx, scope.organization_id)
                .await?;
        } else {
            self.authority
                .lock_org_shared(tx, scope.organization_id)
                .await?;
        }
        let quota = self
            .authority
            .check_write_access(tx, scope.organization_id)
            .await;
        if level == MemoryScope::Personal {
            lock_personal_member(tx, scope.organization_id, admission.account_id).await?;
            share_workspace_admission(tx, scope).await?;
        } else if level == MemoryScope::Workspace {
            lock_workspace(tx, scope).await?;
        } else {
            share_workspace_admission(tx, scope).await?;
        }
        let human = self
            .delegated_identity(tx, bearer, BearerSurface::Mcp, scope, action)
            .await?;
        if (level == MemoryScope::Organization && human.organization_role < OrgRole::Admin)
            || (level == MemoryScope::Personal && human.organization_role < OrgRole::Member)
        {
            return Err(AuthorityError::Denied.into());
        }
        quota?;
        Ok(human)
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
        self.delegated_admissions(
            tx,
            bearer,
            surface,
            scope.organization_id,
            &[scope.workspace_id],
        )
        .await?
        .pop()
        .ok_or(AuthError::Unauthorized)
    }

    async fn delegated_admissions(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        token: &str,
        surface: BearerSurface,
        organization: Uuid,
        candidates: &[Uuid],
    ) -> Result<Vec<DelegatedAdmission>> {
        let (secret, selector, sql) =
            if surface == BearerSurface::Mcp && token.starts_with(oauth::ACCESS_PREFIX) {
                (
                    Secret::parse(token, oauth::ACCESS_PREFIX)?,
                    self.mcp_resource(),
                    OAUTH_ADMISSION,
                )
            } else {
                let (surface, secret) = pat::pat_secret(token, surface)?;
                (secret, pat::surface_text(surface).into(), PAT_ADMISSION)
            };
        // Credential validity and all requested Workspace grants share one snapshot.
        let rows: Vec<DelegatedAdmission> = sqlx::query_as(sql)
            .bind(organization)
            .bind(candidates)
            .bind(secret.id)
            .bind(self.authority.authorizer().single_organization())
            .bind(selector)
            .fetch_all(&mut **tx)
            .await?;
        if rows
            .first()
            .is_some_and(|row| !matches_digest(&row.verifier, &secret.verifier()))
        {
            return Err(AuthError::Unauthorized);
        }
        Ok(rows)
    }
}

const PAT_ADMISSION: &str = concat!(
    "SELECT candidate.id AS workspace_id, pat.account_id, pat.verifier, binding.scope, authority.*
     FROM personal_access_tokens pat CROSS JOIN unnest($2::uuid[]) candidate(id)
     LEFT JOIN personal_access_token_workspaces binding ON (binding.organization_id, binding.token_id, binding.workspace_id)
          = (pat.organization_id, pat.id, candidate.id)
     LEFT JOIN LATERAL (", workspace_authority_sql!("pat.account_id", "$4", "candidate.id"), ") authority ON true
     WHERE pat.organization_id = $1 AND pat.id = $3 AND pat.surface = $5
     AND pat.revoked_at IS NULL AND (pat.expires_at IS NULL OR pat.expires_at > statement_timestamp())
     ORDER BY candidate.id"
);
const OAUTH_ADMISSION: &str = concat!(
    "SELECT candidate.id AS workspace_id, g.account_id, t.verifier, binding.scope, authority.* FROM oauth_tokens t
     JOIN oauth_grants g ON (g.organization_id, g.id) = (t.organization_id, t.grant_id)
     CROSS JOIN unnest($2::uuid[]) candidate(id)
     LEFT JOIN oauth_grant_workspaces binding ON (binding.organization_id, binding.grant_id, binding.workspace_id)
          = (g.organization_id, g.id, candidate.id)
     LEFT JOIN LATERAL (", workspace_authority_sql!("g.account_id", "$4", "candidate.id"), ") authority ON true
     WHERE t.organization_id = $1 AND t.id = $3 AND t.kind = 'access' AND g.resource = $5
       AND t.revoked_at IS NULL AND t.expires_at > statement_timestamp()
       AND g.revoked_at IS NULL AND g.expires_at > statement_timestamp()
     ORDER BY candidate.id"
);

#[derive(sqlx::FromRow)]
struct DelegatedAdmission {
    workspace_id: Uuid,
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
    pub account_id: Option<Uuid>,
    pub(crate) surface: BearerSurface,
    pub token: crate::config::SecretValue,
}

pub(crate) enum McpPrincipal {
    Human(AuthorizedHuman),
    Agent(super::AgentAuthority),
}

/// Live facts for discovery only. An actual tool call revalidates its credential and operation.
pub(crate) struct VisibleWorkspace {
    pub scope: WorkspaceScope,
    pub admission: WorkspaceAdmission,
    pub account: Uuid,
    pub agent: Option<AgentDiscovery>,
    human_write: bool,
}

pub(crate) struct AgentDiscovery {
    pub identity: super::AgentAuthority,
    pub permissions: Vec<String>,
    pub automation_enabled: bool,
}

impl VisibleWorkspace {
    pub(crate) fn admitted(&self, action: WorkspaceAction) -> Option<McpPrincipal> {
        if let Some(agent) = &self.agent {
            let required = match action {
                WorkspaceAction::Read => "read",
                WorkspaceAction::Write => "write",
                WorkspaceAction::AutomationWrite => "automation_write",
                _ => return None,
            };
            if !agent
                .permissions
                .iter()
                .any(|permission| permission == required)
            {
                return None;
            }
            self.admission
                .authorize_agent_owner(self.account, action)
                .ok()?;
            Some(McpPrincipal::Agent(agent.identity))
        } else {
            if matches!(
                action,
                WorkspaceAction::Write | WorkspaceAction::AutomationWrite
            ) && !self.human_write
            {
                return None;
            }
            self.admission
                .authorize(self.account, action)
                .ok()
                .map(McpPrincipal::Human)
        }
    }

    pub(crate) fn claim_notice_eligible(&self) -> bool {
        self.agent
            .as_ref()
            .is_some_and(|agent| agent.automation_enabled)
            && self.admitted(WorkspaceAction::Read).is_some()
            && self
                .admission
                .authorize_agent_owner(self.account, WorkspaceAction::Write)
                .is_ok()
    }
}

impl McpCaller {
    pub(crate) async fn discovery_snapshot(
        &self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<Vec<VisibleWorkspace>> {
        let token = self.token.expose();
        let organization_id = self.organization_id;
        if self.is_agent {
            let Some(&workspace_id) = self.workspaces.keys().next() else {
                return Ok(Vec::new());
            };
            let scope = WorkspaceScope {
                organization_id,
                workspace_id,
            };
            return match auth.agent_discovery(tx, token, scope).await {
                Ok((agent, admission)) => Ok(vec![VisibleWorkspace {
                    scope,
                    account: agent.identity.owner_account_id,
                    admission,
                    agent: Some(agent),
                    human_write: false,
                }]),
                Err(
                    AuthError::Unauthorized
                    | AuthError::NotFound
                    | AuthError::Authority(AuthorityError::Denied),
                ) => Ok(Vec::new()),
                Err(error) => Err(error),
            };
        }
        let candidates: Vec<_> = self.workspaces.keys().copied().collect();
        let rows = match auth
            .delegated_admissions(tx, token, self.surface, organization_id, &candidates)
            .await
        {
            Ok(rows) => rows,
            Err(AuthError::Unauthorized) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let grant = row.scope.as_deref()?;
                let admission = row.workspace().ok()?;
                Some(VisibleWorkspace {
                    scope: WorkspaceScope {
                        organization_id,
                        workspace_id: row.workspace_id,
                    },
                    account: row.account_id,
                    admission,
                    agent: None,
                    human_write: grant == "write",
                })
            })
            .collect())
    }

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
                auth.delegated_identity(tx, token, self.surface, scope, action)
                    .await?,
            )
        };
        Ok((scope, principal))
    }
}

impl AuthService {
    pub(crate) async fn authenticate_agent_mcp(&self, token: &str) -> Result<McpCaller> {
        if !token.starts_with(super::fleet::agents::AGENT_PREFIX) {
            return Err(AuthError::Unauthorized);
        }
        self.authenticate_mcp(token).await
    }

    pub(crate) async fn authenticate_mcp(&self, token: &str) -> Result<McpCaller> {
        let mut tx = self.begin_read().await?;
        let caller = self
            .authenticate_bearer_snapshot(&mut tx, token, BearerSurface::Mcp)
            .await?;
        tx.commit().await?;
        Ok(caller)
    }

    pub(super) async fn authenticate_bearer_snapshot(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        token: &str,
        surface: BearerSurface,
    ) -> Result<McpCaller> {
        if token.starts_with(super::fleet::agents::AGENT_PREFIX) {
            let secret = Secret::parse(token, super::fleet::agents::AGENT_PREFIX)?;
            let scope = self.agent_credential_scope(tx, &secret).await?;
            return Ok(McpCaller {
                credential_id: secret.id,
                organization_id: scope.organization_id,
                workspaces: BTreeMap::from([(scope.workspace_id, "agent".into())]),
                is_agent: true,
                account_id: None,
                surface,
                token: crate::config::SecretValue::new(token.to_owned()),
            });
        }
        let (credential_id, organization_id, account_id, workspaces) = {
            // Admission uses the credential's own scope. A valid token used against a
            // different Workspace fails authorization inside the operation, not OAuth discovery.
            let (secret, row) = if surface == BearerSurface::Mcp
                && token.starts_with(oauth::ACCESS_PREFIX)
            {
                let secret = Secret::parse(token, oauth::ACCESS_PREFIX)?;
                let row = sqlx::query_as::<_, (Uuid, Uuid, Vec<u8>, Json<BTreeMap<Uuid, String>>)>(
                    "SELECT g.organization_id, g.account_id, t.verifier, COALESCE((SELECT jsonb_object_agg(workspace_id, scope)
                     FROM oauth_grant_workspaces w WHERE (w.organization_id, w.grant_id) = (g.organization_id, g.id)), '{}'::jsonb)
                     FROM oauth_tokens t JOIN oauth_grants g ON (g.organization_id, g.id) = (t.organization_id, t.grant_id)
                     WHERE t.id = $1 AND t.kind = 'access' AND g.resource = $2
                       AND t.revoked_at IS NULL AND t.expires_at > clock_timestamp()
                       AND g.revoked_at IS NULL AND g.expires_at > clock_timestamp()",
                )
                .bind(secret.id).bind(self.mcp_resource()).fetch_optional(&mut **tx).await?;
                (secret, row)
            } else {
                let (surface, secret) = pat::pat_secret(token, surface)?;
                let row = sqlx::query_as::<_, (Uuid, Uuid, Vec<u8>, Json<BTreeMap<Uuid, String>>)>(
                    "SELECT p.organization_id, p.account_id, p.verifier, COALESCE((SELECT jsonb_object_agg(workspace_id, scope)
                     FROM personal_access_token_workspaces w WHERE (w.organization_id, w.token_id) = (p.organization_id, p.id)), '{}'::jsonb)
                     FROM personal_access_tokens p WHERE p.id = $1 AND p.surface = $2
                       AND p.revoked_at IS NULL AND (p.expires_at IS NULL OR p.expires_at > clock_timestamp())",
                )
                .bind(secret.id).bind(pat::surface_text(surface)).fetch_optional(&mut **tx).await?;
                (secret, row)
            };
            let (organization_id, account_id, verifier, Json(workspaces)) =
                row.ok_or(AuthError::Unauthorized)?;
            if !matches_digest(&verifier, &secret.verifier()) {
                return Err(AuthError::Unauthorized);
            }
            (secret.id, organization_id, account_id, workspaces)
        };
        Ok(McpCaller {
            credential_id,
            organization_id,
            workspaces,
            is_agent: false,
            account_id: Some(account_id),
            surface,
            token: crate::config::SecretValue::new(token.to_owned()),
        })
    }
}

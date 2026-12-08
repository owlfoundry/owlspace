use owlspace_types::auth::{
    ExchangeCodeMetadata, IssuedExchangeCode, IssuedPat, PatCredentials, PatMetadata, PatRequest,
    PatScope, PatSurface, PatWorkspace,
};
use sqlx::{Postgres, Transaction, types::Json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{AuthError, AuthService, Result, Secret, StepUpProof, VerifiedSession, matches_digest};
use crate::authority::{
    AuthorityError, AuthorizedHuman, HumanCaller, OrgRole, StepUp, WorkspaceAction, WorkspaceScope,
    lock_accounts, lock_workspace,
};

const MCP_PREFIX: &str = "owls_mcp_";
const ALL_PREFIX: &str = "owls_pat_";
const CODE_PREFIX: &str = "owls_setup_";

/// Trusted adapter surface at which a PAT is presented.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PatRequestSurface {
    Machine,
    Mcp,
}

fn prefix(surface: PatSurface) -> &'static str {
    match surface {
        PatSurface::McpOnly => MCP_PREFIX,
        PatSurface::All => ALL_PREFIX,
    }
}

fn surface_text(surface: PatSurface) -> &'static str {
    match surface {
        PatSurface::McpOnly => "mcp_only",
        PatSurface::All => "all",
    }
}

fn scope_text(scope: PatScope) -> &'static str {
    match scope {
        PatScope::Read => "read",
        PatScope::Write => "write",
    }
}

#[derive(sqlx::FromRow)]
struct StoredGrant {
    id: Uuid,
    organization_id: Uuid,
    label: String,
    surface: String,
    workspaces: Json<Vec<PatWorkspace>>,
    expires_at: Option<OffsetDateTime>,
    setup_id: Option<Uuid>,
    code_expires_at: Option<OffsetDateTime>,
}

struct Grant {
    organization_id: Uuid,
    label: String,
    surface: PatSurface,
    workspaces: Vec<PatWorkspace>,
    expires_at: Option<OffsetDateTime>,
}

impl Grant {
    fn from_request(input: PatRequest) -> Result<Self> {
        let label = input.label.trim();
        let mut workspaces = input.workspaces;
        workspaces.sort_unstable_by_key(|ws| ws.workspace_id);
        if !(1..=100).contains(&workspaces.len())
            || workspaces
                .windows(2)
                .any(|pair| pair[0].workspace_id == pair[1].workspace_id)
            || !(1..=100).contains(&label.chars().count())
            || label.chars().any(char::is_control)
        {
            return Err(AuthError::Invalid);
        }
        let expires_at = input
            .expires_at
            .as_deref()
            .map(|s| OffsetDateTime::parse(s, &Rfc3339))
            .transpose()
            .map_err(|_| AuthError::Invalid)?;
        Ok(Self {
            organization_id: input.organization_id,
            label: label.into(),
            surface: input.surface,
            workspaces,
            expires_at,
        })
    }

    fn pat_metadata(self, id: Uuid, setup_id: Option<Uuid>) -> Result<PatMetadata> {
        Ok(PatMetadata {
            id,
            organization_id: self.organization_id,
            workspaces: self.workspaces,
            label: self.label,
            surface: self.surface,
            expires_at: self.expires_at.map(format_time).transpose()?,
            setup_id,
        })
    }

    fn code_metadata(
        self,
        setup_id: Uuid,
        code_expires_at: OffsetDateTime,
    ) -> Result<ExchangeCodeMetadata> {
        Ok(ExchangeCodeMetadata {
            setup_id,
            organization_id: self.organization_id,
            workspaces: self.workspaces,
            label: self.label,
            surface: self.surface,
            expires_at: format_time(code_expires_at)?,
            pat_expires_at: self.expires_at.map(format_time).transpose()?,
        })
    }
}

impl TryFrom<StoredGrant> for Grant {
    type Error = AuthError;
    fn try_from(row: StoredGrant) -> Result<Self> {
        let surface = match row.surface.as_str() {
            "mcp_only" => PatSurface::McpOnly,
            "all" => PatSurface::All,
            _ => return Err(AuthError::Internal),
        };
        Ok(Self {
            organization_id: row.organization_id,
            label: row.label,
            surface,
            workspaces: row.workspaces.0,
            expires_at: row.expires_at,
        })
    }
}

// Query shape shared by listing and exchange; all Workspace projections are Organization-scoped.
const PATS: &str = "SELECT p.id, p.organization_id, p.label, p.surface, p.expires_at, p.setup_id, NULL::timestamptz AS code_expires_at,
    (SELECT coalesce(jsonb_agg(jsonb_build_object('workspace_id', b.workspace_id, 'scope', b.scope) ORDER BY b.workspace_id), '[]'::jsonb)
     FROM personal_access_token_workspaces b WHERE b.organization_id = p.organization_id AND b.token_id = p.id) AS workspaces
    FROM personal_access_tokens p WHERE p.account_id = $1 AND p.organization_id = $2
    AND p.revoked_at IS NULL AND (p.expires_at IS NULL OR p.expires_at > clock_timestamp()) ORDER BY p.id";
const CODES: &str = "SELECT p.id, p.organization_id, p.label, p.surface, p.pat_expires_at AS expires_at, NULL::uuid AS setup_id, p.expires_at AS code_expires_at,
    (SELECT coalesce(jsonb_agg(jsonb_build_object('workspace_id', b.workspace_id, 'scope', b.scope) ORDER BY b.workspace_id), '[]'::jsonb)
     FROM pat_exchange_code_workspaces b WHERE b.organization_id = p.organization_id AND b.code_id = p.id) AS workspaces
    FROM pat_exchange_codes p WHERE p.account_id = $1 AND p.organization_id = $2 AND p.revoked_at IS NULL
    AND p.consumed_at IS NULL AND p.expires_at > clock_timestamp()
    AND (p.pat_expires_at IS NULL OR p.pat_expires_at > clock_timestamp()) AND ($3::uuid IS NULL OR p.id = $3) ORDER BY p.id";

impl AuthService {
    pub(super) async fn mint_pat(
        &self,
        session: &VerifiedSession,
        input: PatRequest,
    ) -> Result<IssuedPat> {
        let grant = Grant::from_request(input)?;
        let proof = self.step_up(session).await?;
        let mut tx = self.begin().await?;
        self.validate_browser_grant(&mut tx, session, &proof, &grant)
            .await?;
        let issued = issue(&mut tx, session.account_id(), grant, None).await?;
        tx.commit().await?;
        Ok(issued)
    }

    pub(super) async fn mint_exchange_code(
        &self,
        session: &VerifiedSession,
        input: PatRequest,
    ) -> Result<IssuedExchangeCode> {
        let grant = Grant::from_request(input)?;
        let proof = self.step_up(session).await?;
        let mut tx = self.begin().await?;
        self.validate_browser_grant(&mut tx, session, &proof, &grant)
            .await?;
        let secret = Secret::mint()?;
        let code_expires_at: OffsetDateTime = sqlx::query_scalar("INSERT INTO pat_exchange_codes
            (id, account_id, organization_id, verifier, label, surface, pat_expires_at, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, clock_timestamp() + interval '10 minutes') RETURNING expires_at")
            .bind(secret.id).bind(session.account_id()).bind(grant.organization_id).bind(secret.verifier().as_slice())
            .bind(&grant.label).bind(surface_text(grant.surface)).bind(grant.expires_at).fetch_one(&mut *tx).await?;
        for ws in &grant.workspaces {
            sqlx::query("INSERT INTO pat_exchange_code_workspaces (organization_id, code_id, workspace_id, scope) VALUES ($1,$2,$3,$4)")
                .bind(grant.organization_id).bind(secret.id).bind(ws.workspace_id).bind(scope_text(ws.scope)).execute(&mut *tx).await?;
        }
        let exchange = grant.code_metadata(secret.id, code_expires_at)?;
        tx.commit().await?;
        Ok(IssuedExchangeCode {
            exchange,
            code: secret.encode(CODE_PREFIX),
        })
    }

    async fn validate_browser_grant(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        proof: &StepUpProof,
        grant: &Grant,
    ) -> Result<()> {
        let caller = self
            .fence_organization(
                tx,
                session,
                Some(proof),
                grant.organization_id,
                OrgRole::Viewer,
            )
            .await?;
        self.validate_grant(tx, caller, grant).await?;
        // Scope locks may have waited; proof must still be valid for the write.
        self.recheck_caller(tx, session, Some(proof)).await?;
        Ok(())
    }

    async fn validate_grant(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        grant: &Grant,
    ) -> Result<()> {
        if grant.workspaces.is_empty() {
            return Err(AuthError::Unauthorized);
        }
        if grant
            .workspaces
            .iter()
            .any(|ws| ws.scope == PatScope::Write)
        {
            self.authority
                .check_write_access(tx, grant.organization_id)
                .await?;
        }
        for grant_ws in &grant.workspaces {
            let scope = WorkspaceScope {
                organization_id: grant.organization_id,
                workspace_id: grant_ws.workspace_id,
            };
            lock_workspace(tx, scope).await?;
            self.authority
                .authorizer()
                .workspace(
                    tx,
                    caller,
                    scope,
                    match grant_ws.scope {
                        PatScope::Read => WorkspaceAction::Read,
                        PatScope::Write => WorkspaceAction::Write,
                    },
                )
                .await?;
        }
        if let Some(expiry) = grant.expires_at {
            let future: bool = sqlx::query_scalar("SELECT $1 > clock_timestamp()")
                .bind(expiry)
                .fetch_one(&mut **tx)
                .await?;
            if !future {
                return Err(AuthError::Invalid);
            }
        }
        Ok(())
    }

    pub(super) async fn exchange_pat(&self, code: &str) -> Result<IssuedPat> {
        self.rate_limit("pat-exchange", None, 0).await?;
        let secret = Secret::parse(code, CODE_PREFIX)?;
        let mut tx = self.begin().await?;
        let (account, org, verifier): (Uuid, Uuid, Vec<u8>) = sqlx::query_as(
            "SELECT account_id, organization_id, verifier FROM pat_exchange_codes WHERE id = $1",
        )
        .bind(secret.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        if !matches_digest(&verifier, &secret.verifier()) {
            return Err(AuthError::Unauthorized);
        }
        lock_accounts(&mut tx, &[account]).await?;
        self.authority.lock_org(&mut tx, org).await?;
        let row: StoredGrant = sqlx::query_as(CODES)
            .bind(account)
            .bind(org)
            .bind(secret.id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AuthError::Unauthorized)?;
        let grant = Grant::try_from(row)?;
        self.validate_grant(
            &mut tx,
            HumanCaller {
                account_id: account,
                step_up: StepUp::Absent,
            },
            &grant,
        )
        .await?;
        let consumed = sqlx::query("UPDATE pat_exchange_codes SET consumed_at = clock_timestamp()
            WHERE id = $1 AND account_id = $2 AND organization_id = $3 AND consumed_at IS NULL AND revoked_at IS NULL
            AND expires_at > clock_timestamp() AND (pat_expires_at IS NULL OR pat_expires_at > clock_timestamp())")
            .bind(secret.id).bind(account).bind(org).execute(&mut *tx).await?;
        if consumed.rows_affected() != 1 {
            return Err(AuthError::Unauthorized);
        }
        let issued = issue(&mut tx, account, grant, Some(secret.id)).await?;
        tx.commit().await?;
        Ok(issued)
    }

    pub(super) async fn list_pats(
        &self,
        session: &VerifiedSession,
        org: Uuid,
    ) -> Result<PatCredentials> {
        let mut tx = self.begin().await?;
        self.fence_organization(&mut tx, session, None, org, OrgRole::Viewer)
            .await?;
        let pats = sqlx::query_as::<_, StoredGrant>(PATS)
            .bind(session.account_id())
            .bind(org)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|row| {
                let (id, setup_id) = (row.id, row.setup_id);
                Grant::try_from(row)?.pat_metadata(id, setup_id)
            })
            .collect::<Result<_>>()?;
        let pending_codes = sqlx::query_as::<_, StoredGrant>(CODES)
            .bind(session.account_id())
            .bind(org)
            .bind(None::<Uuid>)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|row| {
                let (id, expires) = (row.id, row.code_expires_at.ok_or(AuthError::Internal)?);
                Grant::try_from(row)?.code_metadata(id, expires)
            })
            .collect::<Result<_>>()?;
        tx.commit().await?;
        Ok(PatCredentials {
            pats,
            pending_codes,
        })
    }

    pub(super) async fn revoke_pat(
        &self,
        session: &VerifiedSession,
        org: Uuid,
        id: Uuid,
        exchange: bool,
    ) -> Result<()> {
        let mut tx = self.begin().await?;
        // Revocation is allowed even after Organization membership was removed.
        self.fence_session(&mut tx, session, None).await?;
        let sql = if exchange {
            "UPDATE pat_exchange_codes SET revoked_at = clock_timestamp() WHERE id = $1 AND account_id = $2 AND organization_id = $3 AND revoked_at IS NULL AND consumed_at IS NULL"
        } else {
            "UPDATE personal_access_tokens SET revoked_at = clock_timestamp() WHERE id = $1 AND account_id = $2 AND organization_id = $3 AND revoked_at IS NULL"
        };
        sqlx::query(sql)
            .bind(id)
            .bind(session.account_id())
            .bind(org)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Check a PAT on the transaction that will read or mutate the selected Workspace.
    /// This deliberately has no Organization, BFF-only, management, or step-up action path.
    /// # Errors
    /// Rejects invalid tokens, mismatched surfaces, and insufficient current scope or authority.
    pub async fn authorize_pat(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: PatRequestSurface,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let token_surface = if bearer.starts_with(ALL_PREFIX) {
            PatSurface::All
        } else if surface == PatRequestSurface::Mcp && bearer.starts_with(MCP_PREFIX) {
            PatSurface::McpOnly
        } else {
            return Err(AuthError::Unauthorized);
        };
        let secret = Secret::parse(bearer, prefix(token_surface))?;
        let (account, verifier): (Uuid, Vec<u8>) = sqlx::query_as(
            "SELECT account_id, verifier FROM personal_access_tokens
            WHERE organization_id = $1 AND id = $2 AND surface = $3",
        )
        .bind(scope.organization_id)
        .bind(secret.id)
        .bind(surface_text(token_surface))
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        if !matches_digest(&verifier, &secret.verifier()) {
            return Err(AuthError::Unauthorized);
        }
        lock_accounts(tx, &[account]).await?;
        let live: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM personal_access_tokens
            WHERE organization_id = $1 AND id = $2 AND account_id = $3
            AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > clock_timestamp()))",
        )
        .bind(scope.organization_id)
        .bind(secret.id)
        .bind(account)
        .fetch_one(&mut **tx)
        .await?;
        if !live {
            return Err(AuthError::Unauthorized);
        }
        self.authority.lock_org(tx, scope.organization_id).await?;
        if action == WorkspaceAction::Write {
            self.authority
                .check_write_access(tx, scope.organization_id)
                .await?;
        }
        lock_workspace(tx, scope).await?;
        // The token can expire while waiting for the Organization or Workspace lock.
        let delegation: Option<Option<String>> = sqlx::query_scalar("SELECT b.scope FROM personal_access_tokens p
            LEFT JOIN personal_access_token_workspaces b ON (b.organization_id, b.token_id) = (p.organization_id, p.id) AND b.workspace_id = $4
            WHERE p.organization_id = $1 AND p.id = $2 AND p.account_id = $3
            AND (p.expires_at IS NULL OR p.expires_at > clock_timestamp())")
            .bind(scope.organization_id).bind(secret.id).bind(account).bind(scope.workspace_id).fetch_optional(&mut **tx).await?;
        let delegation = delegation
            .ok_or(AuthError::Unauthorized)?
            .ok_or(AuthorityError::Denied)?;
        let credential_can = match action {
            WorkspaceAction::Read | WorkspaceAction::Discover => true,
            WorkspaceAction::Write => delegation == "write",
            _ => false,
        };
        if !credential_can {
            return Err(AuthorityError::Denied.into());
        }
        Ok(self
            .authority
            .authorizer()
            .workspace(
                tx,
                HumanCaller {
                    account_id: account,
                    step_up: StepUp::Absent,
                },
                scope,
                action,
            )
            .await?)
    }
}

async fn issue(
    tx: &mut Transaction<'_, Postgres>,
    account: Uuid,
    grant: Grant,
    setup_id: Option<Uuid>,
) -> Result<IssuedPat> {
    let secret = Secret::mint()?;
    sqlx::query("INSERT INTO personal_access_tokens
        (id, account_id, organization_id, verifier, label, surface, expires_at, setup_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(secret.id).bind(account).bind(grant.organization_id).bind(secret.verifier().as_slice()).bind(&grant.label)
        .bind(surface_text(grant.surface)).bind(grant.expires_at).bind(setup_id).execute(&mut **tx).await?;
    for ws in &grant.workspaces {
        sqlx::query("INSERT INTO personal_access_token_workspaces (organization_id, token_id, workspace_id, scope) VALUES ($1,$2,$3,$4)")
            .bind(grant.organization_id).bind(secret.id).bind(ws.workspace_id).bind(scope_text(ws.scope)).execute(&mut **tx).await?;
    }
    let token = secret.encode(prefix(grant.surface));
    Ok(IssuedPat {
        pat: grant.pat_metadata(secret.id, setup_id)?,
        token,
    })
}

fn format_time(value: OffsetDateTime) -> Result<String> {
    value.format(&Rfc3339).map_err(|_| AuthError::Internal)
}

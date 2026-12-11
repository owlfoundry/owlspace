use owlspace_types::auth::{
    ExchangeCodeMetadata, IssuedExchangeCode, IssuedPat, PatCredentials, PatMetadata, PatRequest,
    PatScope, PatSurface, PatWorkspace,
};
use sqlx::{Postgres, Transaction, types::Json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{AuthError, AuthService, Result, Secret, StepUpProof, VerifiedSession, matches_digest};
use crate::authority::{
    AuthorityError, AuthorizedHuman, DefaultAccess, HumanCaller, OrgRole, StepUp, WorkspaceAction,
    WorkspaceAdmission, WorkspaceRole, WorkspaceScope, lock_accounts, lock_workspace,
    workspace_authority_sql,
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

    fn workspace_columns(&self) -> (Vec<Uuid>, Vec<&'static str>) {
        self.workspaces
            .iter()
            .map(|ws| (ws.workspace_id, scope_text(ws.scope)))
            .unzip()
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
        self.limiter.check("pat-issue", session.account_id(), 30)?;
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
        self.limiter.check("code-issue", session.account_id(), 30)?;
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
        let (workspace_ids, scopes) = grant.workspace_columns();
        sqlx::query("INSERT INTO pat_exchange_code_workspaces (organization_id, code_id, workspace_id, scope)
            SELECT $1,$2,workspace_id,scope FROM UNNEST($3::uuid[], $4::text[]) AS selected(workspace_id, scope)")
            .bind(grant.organization_id).bind(secret.id).bind(workspace_ids).bind(scopes).execute(&mut *tx).await?;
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
        let mut tx = self.begin_read().await?;
        self.check_session(&mut tx, session, false).await?;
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
        self.limiter
            .check("credential-revoke", session.account_id(), 30)?;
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
        let (token_surface, secret) = pat_secret(bearer, surface)?;
        let admission = load_pat(
            tx,
            scope,
            &secret,
            token_surface,
            self.authority.authorizer().single_organization(),
        )
        .await?;
        match action {
            WorkspaceAction::Read | WorkspaceAction::Discover => admission.authorize(action),
            WorkspaceAction::Write | WorkspaceAction::AutomationWrite => {
                lock_accounts(tx, &[admission.account_id]).await?;
                self.authority.lock_org(tx, scope.organization_id).await?;
                let quota = self
                    .authority
                    .check_write_access(tx, scope.organization_id)
                    .await;
                let locked = lock_workspace(tx, scope).await;
                // Resolve liveness again after any lock wait, before reporting a denial.
                let live = load_pat(
                    tx,
                    scope,
                    &secret,
                    token_surface,
                    self.authority.authorizer().single_organization(),
                )
                .await?;
                locked?;
                let human = live.authorize(action)?;
                quota?;
                Ok(human)
            }
            _ => Err(AuthorityError::Denied.into()),
        }
    }

    pub(crate) async fn file_pat_identity(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        surface: PatRequestSurface,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let (token_surface, secret) = pat_secret(bearer, surface)?;
        load_pat(
            tx,
            scope,
            &secret,
            token_surface,
            self.authority.authorizer().single_organization(),
        )
        .await?
        .authorize(action)
    }
}

fn pat_secret(bearer: &str, surface: PatRequestSurface) -> Result<(PatSurface, Secret)> {
    let token_surface = if bearer.starts_with(ALL_PREFIX) {
        PatSurface::All
    } else if surface == PatRequestSurface::Mcp && bearer.starts_with(MCP_PREFIX) {
        PatSurface::McpOnly
    } else {
        return Err(AuthError::Unauthorized);
    };
    Ok((token_surface, Secret::parse(bearer, prefix(token_surface))?))
}

#[derive(sqlx::FromRow)]
struct PatAdmission {
    account_id: Uuid,
    verifier: Vec<u8>,
    scope: Option<String>,
    principal_id: Option<Uuid>,
    workspace_role: Option<WorkspaceRole>,
    org_role: Option<OrgRole>,
    active: Option<bool>,
    default_access: Option<DefaultAccess>,
}

impl PatAdmission {
    fn authorize(self, action: WorkspaceAction) -> Result<AuthorizedHuman> {
        let scope = self.scope.ok_or(AuthorityError::Denied)?;
        if matches!(
            action,
            WorkspaceAction::Write | WorkspaceAction::FileWrite | WorkspaceAction::AutomationWrite
        ) && scope != "write"
        {
            return Err(AuthorityError::Denied.into());
        }
        let workspace = WorkspaceAdmission {
            principal_id: self.principal_id,
            workspace_role: self.workspace_role,
            org_role: self.org_role.ok_or(AuthorityError::Denied)?,
            active: self.active.ok_or(AuthorityError::Denied)?,
            default_access: self.default_access.ok_or(AuthorityError::Denied)?,
        };
        Ok(workspace.authorize(self.account_id, action)?)
    }
}

async fn load_pat(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    secret: &Secret,
    surface: PatSurface,
    fixed: bool,
) -> Result<PatAdmission> {
    // A missing credential and a missing Workspace grant are distinct in the same snapshot.
    let row: PatAdmission = sqlx::query_as(concat!(
        "SELECT pat.account_id, pat.verifier, binding.scope, authority.* FROM personal_access_tokens pat
         LEFT JOIN personal_access_token_workspaces binding ON (binding.organization_id, binding.token_id) = (pat.organization_id, pat.id) AND binding.workspace_id = $2
         LEFT JOIN LATERAL (", workspace_authority_sql!("pat.account_id", "$4"), ") authority ON true
         WHERE pat.organization_id = $1 AND pat.id = $3 AND pat.surface = $5
         AND pat.revoked_at IS NULL AND (pat.expires_at IS NULL OR pat.expires_at > clock_timestamp())"))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(secret.id).bind(fixed).bind(surface_text(surface))
        .fetch_optional(&mut **tx).await?.ok_or(AuthError::Unauthorized)?;
    if !matches_digest(&row.verifier, &secret.verifier()) {
        return Err(AuthError::Unauthorized);
    }
    Ok(row)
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
    let (workspace_ids, scopes) = grant.workspace_columns();
    sqlx::query("INSERT INTO personal_access_token_workspaces (organization_id, token_id, workspace_id, scope)
        SELECT $1,$2,workspace_id,scope FROM UNNEST($3::uuid[], $4::text[]) AS selected(workspace_id, scope)")
        .bind(grant.organization_id).bind(secret.id).bind(workspace_ids).bind(scopes).execute(&mut **tx).await?;
    let token = secret.encode(prefix(grant.surface));
    Ok(IssuedPat {
        pat: grant.pat_metadata(secret.id, setup_id)?,
        token,
    })
}

fn format_time(value: OffsetDateTime) -> Result<String> {
    value.format(&Rfc3339).map_err(|_| AuthError::Internal)
}

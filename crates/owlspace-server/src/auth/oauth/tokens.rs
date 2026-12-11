use axum::{
    Form, Json,
    extract::{State, rejection::FormRejection},
    http::{HeaderMap, StatusCode, header},
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{
    ACCESS_PREFIX, CODE_PREFIX, OAuthError, OAuthResult, REFRESH_PREFIX, WIRE_SCOPE,
    check_wire_scope,
    client::REFRESH_GRANT,
    consent::{grant_workspaces, lock_workspaces, validate_workspaces},
};
use crate::{
    auth::{AuthService, Secret, hash, matches_digest},
    authority::{AuthorityError, HumanCaller, StepUp, lock_accounts},
};

const INVALID_GRANT: OAuthError = OAuthError::Bad("invalid_grant");
const UNAUTHORIZED_CLIENT: OAuthError = OAuthError::Bad("unauthorized_client");

#[derive(Deserialize)]
pub(super) struct TokenRequest {
    grant_type: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    resource: Option<String>,
    scope: Option<String>,
    code: Option<String>,
    redirect_uri: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct RevocationRequest {
    client_id: Option<String>,
    client_secret: Option<String>,
    token: Option<String>,
}

#[derive(Serialize)]
pub(super) struct TokenResponse {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    scope: &'static str,
}

#[derive(Clone, Copy)]
enum Kind {
    Code,
    Access,
    Refresh,
}

impl Kind {
    const fn prefix(self) -> &'static str {
        match self {
            Self::Code => CODE_PREFIX,
            Self::Access => ACCESS_PREFIX,
            Self::Refresh => REFRESH_PREFIX,
        }
    }

    const fn token_kind(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Refresh => "refresh",
            Self::Code => unreachable!(),
        }
    }
}

#[derive(sqlx::FromRow)]
struct Credential {
    organization_id: Uuid,
    grant_id: Uuid,
    account_id: Uuid,
    verifier: Vec<u8>,
    redirect_uri: Option<String>,
    code_challenge: Option<Vec<u8>>,
}

async fn credential(
    db: &mut PgConnection,
    kind: Kind,
    secret: &Secret,
    client_id: &str,
    resource: &str,
) -> OAuthResult<Option<Credential>> {
    let stmt = if matches!(kind, Kind::Code) {
        "SELECT c.organization_id, c.grant_id, g.account_id, c.verifier,
            c.redirect_uri, c.code_challenge_s256 AS code_challenge
         FROM oauth_auth_codes c JOIN oauth_grants g ON (g.organization_id, g.id) = (c.organization_id, c.grant_id)
         JOIN oauth_clients client ON client.client_id = g.client_id AND client.token_endpoint_auth_method = 'none'
         WHERE c.id = $1 AND g.client_id = $2 AND g.resource = $3"
    } else {
        "SELECT c.organization_id, c.grant_id, g.account_id, c.verifier,
            NULL::text AS redirect_uri, NULL::bytea AS code_challenge
         FROM oauth_tokens c JOIN oauth_grants g ON (g.organization_id, g.id) = (c.organization_id, c.grant_id)
         JOIN oauth_clients client ON client.client_id = g.client_id AND client.token_endpoint_auth_method = 'none'
         WHERE c.id = $1 AND g.client_id = $2 AND g.resource = $3 AND c.kind = $4"
    };
    let query = sqlx::query_as::<_, Credential>(stmt)
        .bind(secret.id)
        .bind(client_id)
        .bind(resource);
    let query = if matches!(kind, Kind::Code) {
        query
    } else {
        query.bind(kind.token_kind())
    };
    Ok(query
        .fetch_optional(db)
        .await?
        .filter(|row| matches_digest(&row.verifier, &secret.verifier())))
}

#[derive(sqlx::FromRow)]
struct Live {
    expires_at: OffsetDateTime,
    used: bool,
    revoked: bool,
}

async fn lock_grant(
    tx: &mut Transaction<'_, Postgres>,
    row: &Credential,
) -> OAuthResult<Option<Live>> {
    Ok(sqlx::query_as(
        "SELECT expires_at, false AS used, revoked_at IS NOT NULL AS revoked
        FROM oauth_grants WHERE (organization_id, id, account_id) = ($1, $2, $3) FOR UPDATE",
    )
    .bind(row.organization_id)
    .bind(row.grant_id)
    .bind(row.account_id)
    .fetch_optional(&mut **tx)
    .await?)
}

async fn lock_credential(
    tx: &mut Transaction<'_, Postgres>,
    kind: Kind,
    row: &Credential,
    secret: &Secret,
) -> OAuthResult<Option<Live>> {
    let stmt = if matches!(kind, Kind::Code) {
        "SELECT expires_at, consumed_at IS NOT NULL AND expires_at > clock_timestamp() AS used, false AS revoked FROM oauth_auth_codes
         WHERE (organization_id, grant_id, id) = ($1, $2, $3) FOR UPDATE"
    } else {
        "SELECT expires_at, spent_at IS NOT NULL AS used, revoked_at IS NOT NULL AS revoked FROM oauth_tokens
         WHERE (organization_id, grant_id, id) = ($1, $2, $3) FOR UPDATE"
    };
    Ok(sqlx::query_as(stmt)
        .bind(row.organization_id)
        .bind(row.grant_id)
        .bind(secret.id)
        .fetch_optional(&mut **tx)
        .await?)
}

pub(super) async fn token(
    State(auth): State<AuthService>,
    headers: HeaderMap,
    form: Result<Form<TokenRequest>, FormRejection>,
) -> OAuthResult<Json<TokenResponse>> {
    let Form(form) = form.map_err(|_| OAuthError::Bad("invalid_request"))?;
    let (kind, raw) = match form.grant_type.as_str() {
        "authorization_code" => (Kind::Code, form.code.as_deref()),
        "refresh_token" => (Kind::Refresh, form.refresh_token.as_deref()),
        _ => return Err(OAuthError::Bad("unsupported_grant_type")),
    };
    // Reject invalid scopes before touching the grant or replay state.
    check_wire_scope(form.scope.as_deref())?;
    let resource = auth.mcp_resource();
    if form.resource.as_deref() != Some(resource.as_str()) {
        return Err(OAuthError::Bad("invalid_target"));
    }
    if headers.contains_key(header::AUTHORIZATION) || form.client_secret.is_some() {
        return Err(OAuthError::Bad("invalid_client"));
    }
    let client = form
        .client_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .ok_or(OAuthError::Bad("invalid_client"))?;
    let (secret, row) = exchange_credential(&auth, &form, client, &resource, kind, raw).await?;
    let mut tx = auth.begin().await?;
    lock_accounts(&mut tx, &[row.account_id]).await?;
    auth.authority
        .lock_org(&mut tx, row.organization_id)
        .await
        .map_err(|error| admission_error(&error))?;
    let workspaces = grant_workspaces(&mut tx, row.organization_id, row.grant_id).await?;
    lock_workspaces(&mut tx, row.organization_id, &workspaces)
        .await
        .map_err(|error| admission_error(&error))?;
    let allow_refresh = sqlx::query_scalar::<_, bool>(
        "SELECT $2 = ANY(grant_types) FROM oauth_clients WHERE client_id = $1 FOR SHARE",
    )
    .bind(client)
    .bind(REFRESH_GRANT)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(INVALID_GRANT)?;
    let unauthorized = matches!(kind, Kind::Refresh) && !allow_refresh;
    let rejected = || {
        if unauthorized {
            UNAUTHORIZED_CLIENT
        } else {
            INVALID_GRANT
        }
    };
    let grant = lock_grant(&mut tx, &row).await?.ok_or_else(rejected)?;
    let live = lock_credential(&mut tx, kind, &row, &secret)
        .await?
        .ok_or_else(rejected)?;
    if live.used {
        // A proved replay still revokes the family after expiry or a CIMD grant downgrade.
        revoke_family(&mut tx, &row).await?;
        tx.commit().await?;
        return Err(rejected());
    }
    if unauthorized || grant.revoked || live.revoked {
        return Err(rejected());
    }
    let caller = HumanCaller {
        account_id: row.account_id,
        step_up: StepUp::Absent,
    };
    validate_workspaces(&auth, &mut tx, caller, row.organization_id, &workspaces)
        .await
        .map_err(|error| admission_error(&error))?;
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    if live.expires_at <= now || grant.expires_at <= now {
        return Err(INVALID_GRANT);
    }
    let stmt = if matches!(kind, Kind::Code) {
        "UPDATE oauth_auth_codes SET consumed_at = $4 WHERE (organization_id, grant_id, id) = ($1, $2, $3)"
    } else {
        "UPDATE oauth_tokens SET spent_at = $4 WHERE (organization_id, grant_id, id) = ($1, $2, $3)"
    };
    sqlx::query(stmt)
        .bind(row.organization_id)
        .bind(row.grant_id)
        .bind(secret.id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    let tokens = issue_tokens(&mut tx, &row, now, grant.expires_at, allow_refresh).await?;
    tx.commit().await?;
    Ok(Json(tokens))
}

async fn exchange_credential(
    auth: &AuthService,
    form: &TokenRequest,
    client: &str,
    resource: &str,
    kind: Kind,
    raw: Option<&str>,
) -> OAuthResult<(Secret, Credential)> {
    let invalid = match raw.map(|value| Secret::parse(value, kind.prefix())) {
        Some(Ok(secret)) => {
            if let Some(row) = credential(
                &mut *auth.pool.acquire().await?,
                kind,
                &secret,
                client,
                resource,
            )
            .await?
            {
                if matches!(kind, Kind::Code) && !valid_code_proof(form, &row) {
                    return Err(INVALID_GRANT);
                }
                return Ok((secret, row));
            }
            INVALID_GRANT
        }
        Some(Err(_)) => INVALID_GRANT,
        None => OAuthError::Bad("invalid_request"),
    };
    // A code-only client cannot use the refresh grant even without a valid token.
    if matches!(kind, Kind::Refresh)
        && sqlx::query_scalar::<_, bool>(
            "SELECT $2 = ANY(grant_types) FROM oauth_clients WHERE client_id = $1",
        )
        .bind(client)
        .bind(REFRESH_GRANT)
        .fetch_optional(&auth.pool)
        .await?
            == Some(false)
    {
        return Err(UNAUTHORIZED_CLIENT);
    }
    Err(invalid)
}

fn valid_code_proof(form: &TokenRequest, row: &Credential) -> bool {
    let Some(verifier) = form.code_verifier.as_deref() else {
        return false;
    };
    form.redirect_uri.as_deref() == row.redirect_uri.as_deref()
        && (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        && row
            .code_challenge
            .as_deref()
            .is_some_and(|challenge| matches_digest(challenge, &hash(verifier.as_bytes())))
}

async fn issue_tokens(
    tx: &mut Transaction<'_, Postgres>,
    row: &Credential,
    now: OffsetDateTime,
    grant_expiry: OffsetDateTime,
    allow_refresh: bool,
) -> OAuthResult<TokenResponse> {
    let access = Secret::mint().map_err(|_| OAuthError::Internal)?;
    let refresh = allow_refresh
        .then(Secret::mint)
        .transpose()
        .map_err(|_| OAuthError::Internal)?;
    let access_expires = (now + Duration::minutes(15)).min(grant_expiry);
    for (secret, kind, expires_at) in std::iter::once((&access, Kind::Access, access_expires))
        .chain(
            refresh
                .as_ref()
                .map(|secret| (secret, Kind::Refresh, grant_expiry)),
        )
    {
        sqlx::query(
            "INSERT INTO oauth_tokens (id, organization_id, grant_id, kind, verifier, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(secret.id)
        .bind(row.organization_id)
        .bind(row.grant_id)
        .bind(kind.token_kind())
        .bind(secret.verifier().as_slice())
        .bind(expires_at)
        .execute(&mut **tx)
        .await?;
    }
    Ok(TokenResponse {
        access_token: access.encode(ACCESS_PREFIX),
        token_type: "Bearer",
        expires_in: (access_expires - now).whole_seconds(),
        refresh_token: refresh.map(|secret| secret.encode(REFRESH_PREFIX)),
        scope: WIRE_SCOPE,
    })
}

fn admission_error(error: &AuthorityError) -> OAuthError {
    match error {
        AuthorityError::Denied | AuthorityError::OrganizationSuspended => INVALID_GRANT,
        _ => OAuthError::Internal,
    }
}

async fn revoke_family(tx: &mut Transaction<'_, Postgres>, row: &Credential) -> OAuthResult<()> {
    sqlx::query(
        "UPDATE oauth_grants SET revoked_at = clock_timestamp()
        WHERE (organization_id, id) = ($1, $2) AND revoked_at IS NULL",
    )
    .bind(row.organization_id)
    .bind(row.grant_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(super) async fn revoke(
    State(auth): State<AuthService>,
    headers: HeaderMap,
    form: Result<Form<RevocationRequest>, FormRejection>,
) -> OAuthResult<StatusCode> {
    let Form(form) = form.map_err(|_| OAuthError::Bad("invalid_request"))?;
    let (Some(raw), Some(client)) = (form.token, form.client_id) else {
        return Ok(StatusCode::OK);
    };
    if headers.contains_key(header::AUTHORIZATION) || form.client_secret.is_some() {
        return Ok(StatusCode::OK);
    }
    let kind = if raw.starts_with(REFRESH_PREFIX) {
        Kind::Refresh
    } else {
        Kind::Access
    };
    let Ok(secret) = Secret::parse(&raw, kind.prefix()) else {
        return Ok(StatusCode::OK);
    };
    let Some(row) = credential(
        &mut *auth.pool.acquire().await?,
        kind,
        &secret,
        &client,
        &auth.mcp_resource(),
    )
    .await?
    else {
        return Ok(StatusCode::OK);
    };
    let mut tx = auth.begin().await?;
    // Match the account fence used by all delegated Workspace writers.
    lock_accounts(&mut tx, &[row.account_id]).await?;
    if let Some(grant) = lock_grant(&mut tx, &row).await?
        && !grant.revoked
        && let Some(live) = lock_credential(&mut tx, kind, &row, &secret).await?
        && !live.revoked
    {
        if matches!(kind, Kind::Refresh) {
            revoke_family(&mut tx, &row).await?;
        } else {
            sqlx::query(
                "UPDATE oauth_tokens SET revoked_at = clock_timestamp()
                WHERE (organization_id, grant_id, id) = ($1, $2, $3)",
            )
            .bind(row.organization_id)
            .bind(row.grant_id)
            .bind(secret.id)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(StatusCode::OK)
}

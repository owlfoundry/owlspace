use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json,
    extract::{Extension, Path, Query, State, rejection::QueryRejection},
    http::StatusCode,
};
use base64::Engine as _;
use owlspace_types::auth::{
    OAuthAuthorizationQuery, OAuthConsentDecision, OAuthConsentRedirect, OAuthConsentResponse,
    OAuthEligibleOrganization, OAuthEligibleWorkspace, OAuthGrantMetadata, OAuthRegistrationMethod,
    PatScope, PatWorkspace,
};
use ring::hmac;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{
    Authorization, B64, CODE_PREFIX, OAuth, OAuthError, OAuthResult, checked_client, redirect,
};
use crate::{
    auth::{
        AuthError, AuthService, BrowserMutation, Secret, VerifiedSession,
        pat::{format_time, scope_text},
    },
    authority::{
        AuthorityError, HumanCaller, OrgAction, OrgRole, WorkspaceAction, WorkspaceAdmission,
        WorkspaceScope, lock_workspace, workspace_authority_sql,
    },
};

const INTENT_LIFETIME: Duration = Duration::minutes(10);

#[derive(Serialize, Deserialize)]
struct ConsentIntent {
    id: Uuid,
    session: Uuid,
    expires_at: i64,
    authorization: Authorization,
}

impl OAuth {
    fn intent(
        &self,
        session: &VerifiedSession,
        authorization: Authorization,
    ) -> OAuthResult<String> {
        let intent = ConsentIntent {
            id: Uuid::new_v4(),
            session: session.id,
            expires_at: (OffsetDateTime::now_utc() + INTENT_LIFETIME).unix_timestamp(),
            authorization,
        };
        let mut payload = serde_json::to_vec(&intent).map_err(|_| OAuthError::Internal)?;
        let tag = hmac::sign(&self.signing_key, &payload);
        payload.extend_from_slice(tag.as_ref());
        Ok(B64.encode(payload))
    }

    fn verify_intent(&self, session: &VerifiedSession, token: &str) -> OAuthResult<ConsentIntent> {
        let invalid = || OAuthError::Auth(AuthError::Invalid);
        let bytes = B64.decode(token).map_err(|_| invalid())?;
        let (payload, tag) = bytes
            .split_at_checked(bytes.len().saturating_sub(32))
            .ok_or_else(invalid)?;
        hmac::verify(&self.signing_key, payload, tag).map_err(|_| invalid())?;
        let intent: ConsentIntent = serde_json::from_slice(payload).map_err(|_| invalid())?;
        if intent.session != session.id
            || OffsetDateTime::now_utc().unix_timestamp() >= intent.expires_at
        {
            return Err(invalid());
        }
        Ok(intent)
    }
}

#[derive(sqlx::FromRow)]
struct Candidate {
    organization_id: Uuid,
    organization_name: String,
    workspace_id: Uuid,
    workspace_name: String,
    #[sqlx(flatten)]
    admission: WorkspaceAdmission,
}

pub(super) async fn prepare(
    State(auth): State<AuthService>,
    Extension(oauth): Extension<Arc<OAuth>>,
    session: VerifiedSession,
    query: Result<Query<OAuthAuthorizationQuery>, QueryRejection>,
) -> OAuthResult<Json<OAuthConsentResponse>> {
    let Query(query) = query.map_err(|_| OAuthError::Bad("invalid_request"))?;
    let (_, client) = checked_client(&auth, &oauth, &query.client_id, &query.redirect_uri).await?;
    let authorization = Authorization::validate(&query, &auth)?;
    let request_token = oauth.intent(&session, authorization)?;
    let mut tx = auth.begin_read().await?;
    auth.check_session(&mut tx, &session, false).await?;
    let account = session.account_id();
    let candidates: Vec<Candidate> = sqlx::query_as(concat!(
        "SELECT org.id AS organization_id, org.name AS organization_name, ws.id AS workspace_id, ws.name AS workspace_name, admission.*
        FROM organization_members m JOIN organizations org ON org.id = m.organization_id
        JOIN workspaces ws ON ws.organization_id = org.id AND ws.status IN ('active', 'archived')
        JOIN LATERAL (", workspace_authority_sql!("$1", "$2", "ws.id", "org.id"), ") admission ON true
        WHERE m.account_id = $1 AND m.active ORDER BY org.id, ws.id"
    ))
        .bind(account).bind(auth.authority.authorizer().single_organization()).fetch_all(&mut *tx).await?;
    let mut organizations = BTreeMap::<Uuid, (bool, OAuthEligibleOrganization)>::new();
    for candidate in candidates {
        if candidate
            .admission
            .authorize(account, WorkspaceAction::Read)
            .is_err()
        {
            continue;
        }
        let (write_allowed, org) = match organizations.entry(candidate.organization_id) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let can_write = match auth
                    .authority
                    .check_write_access(&mut tx, candidate.organization_id)
                    .await
                {
                    Ok(()) => true,
                    Err(AuthorityError::OrganizationSuspended | AuthorityError::Denied) => false,
                    Err(error) => return Err(AuthError::from(error).into()),
                };
                entry.insert((
                    can_write,
                    OAuthEligibleOrganization {
                        organization_id: candidate.organization_id,
                        organization_name: candidate.organization_name,
                        workspaces: Vec::new(),
                    },
                ))
            }
        };
        let mut scopes = vec![PatScope::Read];
        if *write_allowed
            && candidate
                .admission
                .authorize(account, WorkspaceAction::Write)
                .is_ok()
        {
            scopes.push(PatScope::Write);
        }
        org.workspaces.push(OAuthEligibleWorkspace {
            workspace_id: candidate.workspace_id,
            workspace_name: candidate.workspace_name,
            scopes,
        });
    }
    tx.commit().await?;
    Ok(Json(OAuthConsentResponse {
        client,
        organizations: organizations.into_values().map(|(_, org)| org).collect(),
        request_token,
    }))
}

pub(super) async fn decide(
    State(auth): State<AuthService>,
    Extension(oauth): Extension<Arc<OAuth>>,
    BrowserMutation(session): BrowserMutation,
    Json(decision): Json<OAuthConsentDecision>,
) -> OAuthResult<Json<OAuthConsentRedirect>> {
    let (request_token, selection) = match decision {
        OAuthConsentDecision::Deny { request_token } => (request_token, None),
        OAuthConsentDecision::Approve {
            request_token,
            organization_id,
            workspaces,
        } => (request_token, Some((organization_id, workspaces))),
    };
    let intent = oauth.verify_intent(&session, &request_token)?;
    let request = &intent.authorization;
    if request.resource != auth.mcp_resource() {
        return Err(AuthError::Invalid.into());
    }
    let (name, value) = if let Some((org, mut workspaces)) = selection {
        workspaces.sort_unstable_by_key(|ws| ws.workspace_id);
        if !(1..=100).contains(&workspaces.len())
            || workspaces
                .windows(2)
                .any(|pair| pair[0].workspace_id == pair[1].workspace_id)
        {
            return Err(AuthError::Invalid.into());
        }
        // Revalidate mutable CIMD registration before opening or waiting on a DB transaction.
        let (client, display) =
            checked_client(&auth, &oauth, &request.client_id, &request.redirect_uri).await?;
        let session = auth.verify_provider_session(session).await?;
        let mut tx = auth.begin().await?;
        let caller = auth
            .fence_organization(&mut tx, &session, org, OrgRole::Viewer)
            .await?;
        lock_workspaces(&mut tx, org, &workspaces)
            .await
            .map_err(AuthError::from)?;
        validate_workspaces(&auth, &mut tx, caller, org, &workspaces)
            .await
            .map_err(AuthError::from)?;
        if matches!(display.registration_method, OAuthRegistrationMethod::Cimd) {
            sqlx::query("INSERT INTO oauth_clients (client_id, registration_method, token_endpoint_auth_method, client_name, redirect_uris, grant_types)
                VALUES ($1, 'cimd', 'none', $2, $3, $4) ON CONFLICT (client_id) DO UPDATE
                SET client_name = EXCLUDED.client_name, redirect_uris = EXCLUDED.redirect_uris, grant_types = EXCLUDED.grant_types")
                .bind(&request.client_id).bind(client.client_name).bind(client.redirect_uris).bind(client.grant_types).execute(&mut *tx).await?;
        } else {
            sqlx::query_scalar::<_, String>(
                "SELECT client_id FROM oauth_clients WHERE client_id = $1 FOR KEY SHARE",
            )
            .bind(&request.client_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(OAuthError::Bad("invalid_client"))?;
        }
        auth.recheck_caller(&mut tx, &session).await?;
        if OffsetDateTime::now_utc().unix_timestamp() >= intent.expires_at {
            return Err(AuthError::Invalid.into());
        }
        let inserted = sqlx::query("INSERT INTO oauth_grants (id, organization_id, account_id, client_id, resource, expires_at)
            VALUES ($1, $2, $3, $4, $5, clock_timestamp() + interval '720 hours') ON CONFLICT (id) DO NOTHING")
            .bind(intent.id).bind(org).bind(caller.account_id).bind(&request.client_id).bind(&request.resource).execute(&mut *tx).await?;
        if inserted.rows_affected() != 1 {
            return Err(AuthError::Conflict.into());
        }
        let (ids, scopes): (Vec<_>, Vec<_>) = workspaces
            .iter()
            .map(|ws| (ws.workspace_id, scope_text(ws.scope)))
            .unzip();
        sqlx::query("INSERT INTO oauth_grant_workspaces (organization_id, grant_id, workspace_id, scope)
            SELECT $1, $2, workspace_id, scope FROM UNNEST($3::uuid[], $4::text[]) AS selected(workspace_id, scope)")
            .bind(org).bind(intent.id).bind(ids).bind(scopes).execute(&mut *tx).await?;
        let code = Secret::mint()?;
        sqlx::query("INSERT INTO oauth_auth_codes (id, organization_id, grant_id, verifier, redirect_uri, code_challenge_s256, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, clock_timestamp() + interval '10 minutes')")
            .bind(code.id).bind(org).bind(intent.id).bind(code.verifier().as_slice())
            .bind(&request.redirect_uri).bind(request.code_challenge.as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        ("code", code.encode(CODE_PREFIX))
    } else {
        auth.check_session(&mut *auth.state.pool.acquire().await?, &session, false)
            .await?;
        ("error", "access_denied".to_owned())
    };
    Ok(Json(OAuthConsentRedirect {
        redirect_url: redirect(
            &request.redirect_uri,
            &auth.state.origin,
            request.state.as_deref(),
            name,
            &value,
        ),
    }))
}

pub(super) async fn lock_workspaces(
    tx: &mut Transaction<'_, Postgres>,
    org: Uuid,
    workspaces: &[PatWorkspace],
) -> Result<(), AuthorityError> {
    for ws in workspaces {
        lock_workspace(
            tx,
            WorkspaceScope {
                organization_id: org,
                workspace_id: ws.workspace_id,
            },
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn validate_workspaces(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    caller: HumanCaller,
    org: Uuid,
    workspaces: &[PatWorkspace],
) -> Result<(), AuthorityError> {
    if workspaces.is_empty() {
        return Err(AuthorityError::Denied);
    }
    if workspaces.iter().any(|ws| ws.scope == PatScope::Write) {
        auth.authority.check_write_access(tx, org).await?;
    }
    for workspace in workspaces {
        let scope = WorkspaceScope {
            organization_id: org,
            workspace_id: workspace.workspace_id,
        };
        let admission = auth
            .authority
            .authorizer()
            .workspace_admission(tx, caller, scope)
            .await?;
        admission.authorize(
            caller.account_id,
            match workspace.scope {
                PatScope::Read => WorkspaceAction::Read,
                PatScope::Write => WorkspaceAction::Write,
            },
        )?;
    }
    Ok(())
}

pub(super) async fn grant_workspaces(
    tx: &mut Transaction<'_, Postgres>,
    org: Uuid,
    grant: Uuid,
) -> Result<Vec<PatWorkspace>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT workspace_id, scope FROM oauth_grant_workspaces
        WHERE (organization_id, grant_id) = ($1, $2) ORDER BY workspace_id",
    )
    .bind(org)
    .bind(grant)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(workspace_id, scope)| PatWorkspace {
            workspace_id,
            scope: if scope == "write" {
                PatScope::Write
            } else {
                PatScope::Read
            },
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct ListedGrant {
    id: Uuid,
    client_id: String,
    client_name: String,
    registration_method: String,
    resource: String,
    created_at: OffsetDateTime,
    expires_at: OffsetDateTime,
}

pub(super) async fn list_grants(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
) -> super::super::Result<Json<Vec<OAuthGrantMetadata>>> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, &session).await?;
    let authz = auth.authority.authorizer();
    authz
        .organization(&mut tx, caller, org, OrgAction::Discover)
        .await
        .map_err(|error| match error {
            AuthorityError::Denied => AuthError::NotFound,
            other => other.into(),
        })?;
    let grants: Vec<ListedGrant> = sqlx::query_as("SELECT g.id, g.client_id, c.client_name, c.registration_method,
        g.resource, g.created_at, g.expires_at FROM oauth_grants g JOIN oauth_clients c ON c.client_id = g.client_id
        WHERE g.organization_id = $1 AND g.account_id = $2 AND g.revoked_at IS NULL AND g.expires_at > clock_timestamp()
        ORDER BY g.created_at DESC, g.id")
        .bind(org).bind(caller.account_id).fetch_all(&mut *tx).await?;
    let mut by_grant = BTreeMap::<Uuid, Vec<PatWorkspace>>::new();
    if !grants.is_empty() {
        #[derive(sqlx::FromRow)]
        struct GrantedWorkspace {
            grant_id: Uuid,
            workspace_id: Uuid,
            scope: String,
            #[sqlx(flatten)]
            admission: WorkspaceAdmission,
        }
        let rows = sqlx::query_as::<_, GrantedWorkspace>(concat!(
            "SELECT g.grant_id,g.workspace_id,g.scope,admission.* FROM oauth_grant_workspaces g
            JOIN LATERAL (",
            workspace_authority_sql!("$3", "$4", "g.workspace_id", "$1"),
            ") admission ON true
            WHERE g.organization_id=$1 AND g.grant_id=ANY($2) ORDER BY g.grant_id,g.workspace_id"
        ))
        .bind(org)
        .bind(grants.iter().map(|grant| grant.id).collect::<Vec<_>>())
        .bind(caller.account_id)
        .bind(authz.single_organization())
        .fetch_all(&mut *tx)
        .await?;
        for row in rows {
            if row
                .admission
                .authorize(caller.account_id, WorkspaceAction::Read)
                .is_ok()
            {
                by_grant
                    .entry(row.grant_id)
                    .or_default()
                    .push(PatWorkspace {
                        workspace_id: row.workspace_id,
                        scope: if row.scope == "write" {
                            PatScope::Write
                        } else {
                            PatScope::Read
                        },
                    });
            }
        }
    }
    let mut list = Vec::with_capacity(grants.len());
    for grant in grants {
        let workspaces = by_grant.remove(&grant.id).unwrap_or_default();
        list.push(OAuthGrantMetadata {
            id: grant.id,
            organization_id: org,
            client_id: grant.client_id,
            client_name: grant.client_name,
            registration_method: if grant.registration_method == "cimd" {
                OAuthRegistrationMethod::Cimd
            } else {
                OAuthRegistrationMethod::Dcr
            },
            resource: grant.resource,
            created_at: format_time(grant.created_at)?,
            expires_at: format_time(grant.expires_at)?,
            workspaces,
        });
    }
    tx.commit().await?;
    Ok(Json(list))
}

pub(super) async fn revoke_grant(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, grant)): Path<(Uuid, Uuid)>,
) -> super::super::Result<StatusCode> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session).await?;
    let updated = sqlx::query(
        "UPDATE oauth_grants SET revoked_at = coalesce(revoked_at, clock_timestamp())
        WHERE (organization_id, id, account_id) = ($1, $2, $3)",
    )
    .bind(org)
    .bind(grant)
    .bind(caller.account_id)
    .execute(&mut *tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(AuthError::NotFound);
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

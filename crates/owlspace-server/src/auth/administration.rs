//! Same-origin administration adapters for the Core authority services.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};
use owlspace_types::{TenancyMode, administration as dto};
use serde::Deserialize;
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AuthError, AuthService, BrowserMutation, Result, VerifiedSession, extract::ApiJson,
    http::Source,
};
use crate::{
    UsageEvent, UsageResource,
    authority::{
        Authority, AuthorityError, DefaultAccess, GroupChange, HumanCaller, InviteBounds,
        InviteMint, InviteScope, OrgRole, WorkspaceLifecycle, WorkspaceRole, WorkspaceScope,
    },
};

pub(super) fn routes(tenancy: TenancyMode) -> Router<AuthService> {
    let mut routes = Router::new()
        .route("/me", patch(update_profile))
        .route("/organizations/{org}", patch(rename_organization))
        .route("/organizations/{org}/members", get(organization_members))
        .route(
            "/organizations/{org}/members/{account}",
            put(set_organization_member).delete(remove_organization_member),
        )
        .route("/organizations/{org}/workspaces", post(create_workspace))
        .route(
            "/organizations/{org}/workspaces/{workspace}",
            patch(update_workspace).delete(delete_workspace),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/archive",
            post(archive_workspace),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/reopen",
            post(reopen_workspace),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/memberships",
            get(workspace_memberships),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/memberships/{account}",
            put(set_workspace_member).delete(remove_workspace_member),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/groups",
            get(workspace_groups).post(create_group),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/groups/{group}",
            patch(rename_group).delete(delete_group),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/groups/{group}/principals/{principal}",
            put(add_group_principal).delete(remove_group_principal),
        )
        .route(
            "/organizations/{org}/invites",
            get(list_invites).post(mint_invite),
        )
        .route(
            "/organizations/{org}/invites/{invite}",
            delete(revoke_invite),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/invites",
            get(list_invites).post(mint_invite),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/invites/{invite}",
            delete(revoke_invite),
        )
        .route("/invites/{token}", get(preview_invite));
    if tenancy == TenancyMode::MultiOrganization {
        routes = routes.route("/organizations", post(create_organization));
    }
    routes
}

pub(super) async fn read_session(
    State(auth): State<AuthService>,
    headers: HeaderMap,
) -> Result<Json<dto::SessionContext>> {
    let mut tx = auth.begin_read().await?;
    let session = auth.authenticate_on(&mut tx, &headers).await?;
    let account_id = session.account_id();
    let (email, display_name) =
        sqlx::query_as("SELECT email, display_name FROM accounts WHERE id = $1")
            .bind(account_id)
            .fetch_one(&mut *tx)
            .await?;
    let organizations = if session.must_change_password {
        Vec::new()
    } else {
        auth.authority
            .session_organizations(&mut tx, account_id)
            .await?
    };
    tx.commit().await?;
    Ok(Json(dto::SessionContext {
        account_id,
        csrf_token: session.csrf_token().to_owned(),
        must_change_password: session.must_change_password,
        email,
        display_name,
        organizations,
    }))
}

async fn update_profile(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    ApiJson(input): ApiJson<dto::ProfileUpdate>,
) -> Result<StatusCode> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session, None).await?;
    Authority::set_display_name(&mut tx, caller, &input.display_name).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn read_admin<'a>(
    auth: &'a AuthService,
    session: &VerifiedSession,
) -> Result<(Transaction<'a, Postgres>, HumanCaller)> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, session, None).await?;
    Ok((tx, caller))
}

const fn scope(org: Uuid, workspace: Uuid) -> WorkspaceScope {
    WorkspaceScope {
        organization_id: org,
        workspace_id: workspace,
    }
}

fn wake_after_commit() -> StatusCode {
    crate::jobs::record_committed_wake(OffsetDateTime::now_utc());
    StatusCode::NO_CONTENT
}

async fn create_organization(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    ApiJson(input): ApiJson<dto::ResourceName>,
) -> Result<impl IntoResponse> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session, None).await?;
    let org = match auth
        .authority
        .create_organization(&mut tx, caller, &input.name)
        .await
    {
        Ok(org) => org,
        Err(error) => return Err(auth.rollback_authority_error(tx, None, error.into()).await),
    };
    tx.commit().await?;
    auth.publish_organization_created(org).await;
    Ok((
        StatusCode::CREATED,
        Json(dto::CreatedOrganization {
            organization_id: org.organization_id,
            default_workspace_id: org.default_workspace_id,
        }),
    ))
}

async fn rename_organization(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(org): Path<Uuid>,
    ApiJson(input): ApiJson<dto::ResourceName>,
) -> Result<StatusCode> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session, None).await?;
    let changes = auth
        .authority
        .rename_organization(&mut tx, caller, org, &input.name)
        .await?;
    changes.commit(tx).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn organization_members(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
) -> Result<Json<Vec<dto::OrgMembership>>> {
    let (mut tx, caller) = read_admin(&auth, &session).await?;
    let members = auth
        .authority
        .organization_members(&mut tx, caller, org)
        .await?;
    tx.commit().await?;
    Ok(Json(members))
}

async fn set_organization_member(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, account)): Path<(Uuid, Uuid)>,
    ApiJson(input): ApiJson<dto::OrgMembershipUpdate>,
) -> Result<StatusCode> {
    change_organization_member(&auth, &session, org, account, Some(input.role.into())).await
}

async fn remove_organization_member(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, account)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    change_organization_member(&auth, &session, org, account, None).await
}

async fn change_organization_member(
    auth: &AuthService,
    session: &VerifiedSession,
    org: Uuid,
    account: Uuid,
    role: Option<OrgRole>,
) -> Result<StatusCode> {
    let mut proof = None;
    loop {
        let mut tx = auth.begin().await?;
        // Authority locks both accounts in ID order and decides if the old or new role is owner.
        let caller = auth
            .recheck_caller(&mut tx, session, proof.as_ref())
            .await?;
        match auth
            .authority
            .change_organization_member(&mut tx, caller, org, account, role)
            .await
        {
            Err(AuthorityError::StepUpRequired) if proof.is_none() => {
                tx.rollback().await?;
                proof = Some(auth.step_up(session).await?);
            }
            Err(error) => return Err(auth.rollback_authority_error(tx, None, error.into()).await),
            Ok(effects) => {
                // Verify the same session and proof under the acquired account locks before commit.
                auth.recheck_caller(&mut tx, session, proof.as_ref())
                    .await?;
                effects.commit(tx, &auth.authority).await?;
                return Ok(wake_after_commit());
            }
        }
    }
}

async fn create_workspace(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(org): Path<Uuid>,
    ApiJson(input): ApiJson<dto::WorkspaceCreate>,
) -> Result<impl IntoResponse> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session, None).await?;
    let scope = match auth
        .authority
        .create_workspace(
            &mut tx,
            caller,
            org,
            &input.name,
            input
                .default_access
                .map_or(DefaultAccess::Write, Into::into),
        )
        .await
    {
        Ok(scope) => scope,
        Err(error) => return Err(auth.rollback_authority_error(tx, None, error.into()).await),
    };
    let changes = auth.authority.organization_changes(&mut tx, org).await?;
    changes.commit(tx).await?;
    auth.publish_usage(UsageEvent::ResourceDelta {
        organization_id: org,
        workspace_id: Some(scope.workspace_id),
        resource: UsageResource::Workspace,
        delta: 1,
    })
    .await;
    Ok((
        StatusCode::CREATED,
        Json(dto::CreatedWorkspace {
            workspace_id: scope.workspace_id,
        }),
    ))
}

async fn update_workspace(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
    ApiJson(input): ApiJson<dto::WorkspaceUpdate>,
) -> Result<StatusCode> {
    let mut tx = auth.begin().await?;
    // Workspace policy changes can lock additional affected accounts. Don't pre-lock only the caller.
    let caller = auth.recheck_caller(&mut tx, &session, None).await?;
    let changes = auth
        .authority
        .update_workspace(
            &mut tx,
            caller,
            scope(org, workspace),
            input.name.as_deref(),
            input.default_access.map(Into::into),
        )
        .await?;
    auth.recheck_caller(&mut tx, &session, None).await?;
    changes.commit(tx).await?;
    Ok(wake_after_commit())
}

async fn archive_workspace(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    set_workspace_lifecycle(
        &auth,
        &session,
        scope(org, workspace),
        WorkspaceLifecycle::Archive,
    )
    .await
}

async fn reopen_workspace(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    set_workspace_lifecycle(
        &auth,
        &session,
        scope(org, workspace),
        WorkspaceLifecycle::Reopen,
    )
    .await
}

async fn delete_workspace(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    set_workspace_lifecycle(
        &auth,
        &session,
        scope(org, workspace),
        WorkspaceLifecycle::Delete,
    )
    .await
}

async fn set_workspace_lifecycle(
    auth: &AuthService,
    session: &VerifiedSession,
    scope: WorkspaceScope,
    change: WorkspaceLifecycle,
) -> Result<StatusCode> {
    let proof = if change == WorkspaceLifecycle::Delete {
        Some(auth.step_up(session).await?)
    } else {
        None
    };
    let mut tx = auth.begin().await?;
    let caller = auth
        .recheck_caller(&mut tx, session, proof.as_ref())
        .await?;
    let effects = auth
        .authority
        .set_workspace_lifecycle(&mut tx, caller, scope, change)
        .await?;
    auth.recheck_caller(&mut tx, session, proof.as_ref())
        .await?;
    effects.commit(tx, &auth.authority).await?;
    Ok(wake_after_commit())
}

async fn workspace_memberships(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<dto::WorkspaceMembership>>> {
    let (mut tx, caller) = read_admin(&auth, &session).await?;
    let members = auth
        .authority
        .workspace_memberships(&mut tx, caller, scope(org, workspace))
        .await?;
    tx.commit().await?;
    Ok(Json(members))
}

async fn set_workspace_member(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, account)): Path<(Uuid, Uuid, Uuid)>,
    ApiJson(input): ApiJson<dto::WorkspaceMembershipUpdate>,
) -> Result<StatusCode> {
    change_workspace_member(
        &auth,
        &session,
        scope(org, workspace),
        account,
        Some(input.role.into()),
    )
    .await
}

async fn remove_workspace_member(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, account)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode> {
    change_workspace_member(&auth, &session, scope(org, workspace), account, None).await
}

async fn change_workspace_member(
    auth: &AuthService,
    session: &VerifiedSession,
    scope: WorkspaceScope,
    account: Uuid,
    role: Option<WorkspaceRole>,
) -> Result<StatusCode> {
    let mut tx = auth.begin().await?;
    let caller = auth.recheck_caller(&mut tx, session, None).await?;
    let effects = match auth
        .authority
        .change_workspace_member(&mut tx, caller, scope, account, role)
        .await
    {
        Ok(effects) => effects,
        Err(error) => {
            return Err(auth
                .rollback_authority_error(tx, Some(scope.workspace_id), error.into())
                .await);
        }
    };
    auth.recheck_caller(&mut tx, session, None).await?;
    effects.commit(tx, &auth.authority).await?;
    Ok(wake_after_commit())
}

async fn workspace_groups(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
) -> Result<Json<Vec<dto::WorkspaceGroup>>> {
    let (mut tx, caller) = read_admin(&auth, &session).await?;
    let groups = auth
        .authority
        .workspace_groups(&mut tx, caller, scope(org, workspace))
        .await?;
    tx.commit().await?;
    Ok(Json(groups))
}

async fn change_group(
    auth: &AuthService,
    session: &VerifiedSession,
    scope: WorkspaceScope,
    change: GroupChange<'_>,
) -> Result<Uuid> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, session, None).await?;
    let (group, changes) = auth
        .authority
        .change_group_with_presence(&mut tx, caller, scope, change)
        .await?;
    changes.commit(tx).await?;
    Ok(group)
}

async fn create_group(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
    ApiJson(input): ApiJson<dto::ResourceName>,
) -> Result<impl IntoResponse> {
    let group_id = change_group(
        &auth,
        &session,
        scope(org, workspace),
        GroupChange::Create(&input.name),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(dto::CreatedGroup { group_id })))
}

async fn rename_group(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, group)): Path<(Uuid, Uuid, Uuid)>,
    ApiJson(input): ApiJson<dto::ResourceName>,
) -> Result<StatusCode> {
    change_group(
        &auth,
        &session,
        scope(org, workspace),
        GroupChange::Rename {
            group,
            name: &input.name,
        },
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_group(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, group)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode> {
    change_group(
        &auth,
        &session,
        scope(org, workspace),
        GroupChange::Delete { group },
    )
    .await?;
    Ok(wake_after_commit())
}

async fn add_group_principal(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, group, principal)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<StatusCode> {
    change_group(
        &auth,
        &session,
        scope(org, workspace),
        GroupChange::Membership {
            group,
            principal,
            present: true,
        },
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_group_principal(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, group, principal)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<StatusCode> {
    change_group(
        &auth,
        &session,
        scope(org, workspace),
        GroupChange::Membership {
            group,
            principal,
            present: false,
        },
    )
    .await?;
    Ok(wake_after_commit())
}

#[derive(Deserialize)]
struct InvitePath {
    org: Uuid,
    workspace: Option<Uuid>,
    invite: Option<Uuid>,
}

impl InvitePath {
    fn scope(&self) -> InviteScope {
        self.workspace
            .map_or(InviteScope::Organization(self.org), |ws| {
                InviteScope::Workspace(scope(self.org, ws))
            })
    }
}

async fn list_invites(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<InvitePath>,
) -> Result<Json<Vec<dto::InviteSummary>>> {
    let (mut tx, caller) = read_admin(&auth, &session).await?;
    let invites = auth
        .authority
        .list_invites(&mut tx, caller, path.scope())
        .await?;
    tx.commit().await?;
    Ok(Json(invites))
}

async fn mint_invite(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<InvitePath>,
    headers: HeaderMap,
    ApiJson(input): ApiJson<dto::InviteCreate>,
) -> Result<impl IntoResponse> {
    let key = headers.get("idempotency-key").map_or_else(
        || Ok(Uuid::new_v4().to_string()),
        |key| {
            key.to_str()
                .map(str::to_owned)
                .map_err(|_| AuthError::Invalid)
        },
    )?;
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session, None).await?;
    let invite = auth
        .authority
        .mint_invite(
            &mut tx,
            caller,
            InviteMint {
                scope: path.scope(),
                role: input.role.into(),
                bounds: InviteBounds {
                    max_uses: input.max_uses,
                    expires_at: input.expires_at,
                },
                idempotency_key: &key,
            },
        )
        .await?;
    tx.commit().await?;
    let status = if invite.token.is_some() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(dto::CreatedInvite {
            invite_id: invite.id,
            token: invite.token,
        }),
    ))
}

async fn revoke_invite(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<InvitePath>,
) -> Result<StatusCode> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, &session, None).await?;
    auth.authority
        .revoke_invite(
            &mut tx,
            caller,
            path.scope(),
            path.invite.ok_or(AuthError::Invalid)?,
        )
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn preview_invite(
    State(auth): State<AuthService>,
    source: Source,
    token: std::result::Result<Path<String>, axum::extract::rejection::PathRejection>,
) -> Result<Response> {
    auth.limiter.check("invite-preview", source.0, 60)?;
    let Path(token) = token.map_err(|_| AuthError::NotFound)?;
    let mut tx = auth.begin_read().await?;
    let (organization_name, workspace_name, role) = auth
        .authority
        .inspect_invite(&mut tx, &token)
        .await?
        .ok_or(AuthError::NotFound)?;
    tx.commit().await?;
    let auth_providers = [
        auth.local_enabled
            .then_some(dto::AuthProvider::LocalPassword),
        auth.owlauth.is_some().then_some(dto::AuthProvider::OwlAuth),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(Json(dto::InvitePreview {
        organization_name,
        workspace_name,
        role: role.into(),
        auth_providers,
    })
    .into_response())
}

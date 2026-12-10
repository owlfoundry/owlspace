use axum::{
    Json,
    extract::{FromRequestParts, Path},
    http::request::Parts,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use uuid::Uuid;

use super::{AuthError, AuthService, Credential, dto, human_caller, policy_dto};
use crate::{
    auth::extract::{ApiJson, invalid_request},
    authority::WorkspaceScope,
    dispatch::{DispatchPolicies, GuardOverrides, PolicyError},
};

#[derive(Deserialize)]
struct PolicyPath {
    org: Uuid,
    workspace: Option<Uuid>,
}

pub(super) struct Context {
    auth: AuthService,
    credential: Credential,
    path: PolicyPath,
}

impl FromRequestParts<AuthService> for Context {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, auth: &AuthService) -> Result<Self, Response> {
        let credential = Credential::from_request_parts(parts, auth)
            .await
            .map_err(IntoResponse::into_response)?;
        let Path(path) = Path::from_request_parts(parts, auth)
            .await
            .map_err(|err| invalid_request(err.status(), err.body_text()))?;
        Ok(Self {
            auth: auth.clone(),
            credential,
            path,
        })
    }
}

impl Context {
    fn scope(&self) -> Result<WorkspaceScope, AuthError> {
        Ok(WorkspaceScope {
            organization_id: self.path.org,
            workspace_id: self.path.workspace.ok_or(AuthError::Invalid)?,
        })
    }
}

pub(super) async fn organization(ctx: Context) -> Result<Json<dto::LoopGuardPolicy>, PolicyError> {
    let policy = DispatchPolicies::new(&ctx.auth)
        .organization(human_caller(&ctx.credential)?, ctx.path.org)
        .await?;
    Ok(Json(policy_dto(policy)))
}

pub(super) async fn set_organization(
    ctx: Context,
    ApiJson(body): ApiJson<dto::SetLoopGuardPolicy>,
) -> Result<Json<dto::LoopGuardPolicy>, PolicyError> {
    let policy = DispatchPolicies::new(&ctx.auth)
        .set_organization(
            human_caller(&ctx.credential)?,
            ctx.path.org,
            overrides(body.expected),
            overrides(body.policy),
        )
        .await?;
    Ok(Json(policy_dto(policy)))
}

pub(super) async fn workspace(ctx: Context) -> Result<Json<dto::LoopGuardPolicy>, PolicyError> {
    let policy = DispatchPolicies::new(&ctx.auth)
        .workspace(human_caller(&ctx.credential)?, ctx.scope()?)
        .await?;
    Ok(Json(policy_dto(policy)))
}

pub(super) async fn set_workspace(
    ctx: Context,
    ApiJson(body): ApiJson<dto::SetLoopGuardPolicy>,
) -> Result<Json<dto::LoopGuardPolicy>, PolicyError> {
    let policy = DispatchPolicies::new(&ctx.auth)
        .set_workspace(
            human_caller(&ctx.credential)?,
            ctx.scope()?,
            overrides(body.expected),
            overrides(body.policy),
        )
        .await?;
    Ok(Json(policy_dto(policy)))
}

const fn overrides(policy: dto::LoopGuardPolicy) -> GuardOverrides {
    GuardOverrides {
        warning: policy.warning,
        hard_stop: policy.hard_stop,
    }
}

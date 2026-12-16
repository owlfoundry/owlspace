//! Workspace dispatch HTTP boundaries. Carrier control uses the internal WS adapter.

use axum::{
    Extension, Json, Router,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use owlspace_types::{auth::AuthFailure, dispatch as dto};
use uuid::Uuid;

use super::{
    AuthError, AuthService,
    files::{Credential, Surface},
    fleet::agents::AGENT_PREFIX,
};
use crate::{
    dispatch::{EffectiveGuard, GuardOverrides, PolicyError, Threshold, ThresholdSource},
    kanban::Caller,
};

mod delivery;
pub(crate) use delivery::{channel_message_dto, input_dto};
mod policy;

const WORKSPACE: &str = "/organizations/{org}/workspaces/{workspace}";

pub(super) fn routes(surface: Surface) -> Router<AuthService> {
    let routes = match surface {
        Surface::Browser => Router::new()
            .route(
                &format!("{WORKSPACE}/channels/{{channel}}/deliveries/{{delivery}}/retry"),
                post(delivery::retry_channel),
            )
            .route(
                "/organizations/{org}/loop-guard-policy",
                get(policy::organization).put(policy::set_organization),
            )
            .route(
                &format!("{WORKSPACE}/loop-guard-policy"),
                get(policy::workspace).put(policy::set_workspace),
            ),
        Surface::Machine => Router::new().nest(
            surface.base(),
            Router::new().nest(
                WORKSPACE,
                Router::new()
                    .route(
                        "/channels/{channel}/deliveries/{delivery}/retry",
                        post(delivery::retry_channel),
                    )
                    .route("/deliveries/{delivery}/claim", post(delivery::claim))
                    .route("/deliveries/{delivery}/input", get(delivery::input))
                    .route(
                        "/deliveries/{delivery}/reconcile",
                        post(delivery::reconcile),
                    )
                    .route("/deliveries/{delivery}/renew", post(delivery::renew))
                    .route("/deliveries/{delivery}/report", post(delivery::report))
                    .route("/deliveries/{delivery}/complete", post(delivery::complete)),
            ),
        ),
    };
    routes.layer(Extension(surface))
}

pub(super) fn human_caller(credential: &Credential) -> Result<Caller<'_>, AuthError> {
    match credential {
        Credential::Browser(session) => Ok(Caller::Session(session)),
        Credential::Machine(bearer) if bearer.starts_with(AGENT_PREFIX) => {
            Err(crate::authority::AuthorityError::Denied.into())
        }
        Credential::Machine(bearer) => Ok(Caller::Delegated(bearer, super::BearerSurface::Machine)),
    }
}

pub(super) fn resume_key(headers: &HeaderMap) -> Result<String, AuthError> {
    headers.get("idempotency-key").map_or_else(
        || Ok(Uuid::new_v4().to_string()),
        |value| {
            value
                .to_str()
                .map(str::to_owned)
                .map_err(|_| AuthError::Invalid)
        },
    )
}

fn error(status: StatusCode, code: &str, message: Option<String>) -> Response {
    (status, Json(AuthFailure::new(code, message))).into_response()
}

impl IntoResponse for PolicyError {
    fn into_response(self) -> Response {
        match self {
            Self::Authority(err) => AuthError::from(err).into_response(),
            Self::Credential(err) => err.into_response(),
            Self::Database(err) => AuthError::from(err).into_response(),
            Self::Idempotency(err) => err.into_response(),
            Self::NotFound => AuthError::NotFound.into_response(),
            Self::Conflict { current } => (
                StatusCode::CONFLICT,
                Json(dto::LoopGuardPolicyConflict {
                    code: "stale_loop_guard_policy".into(),
                    current: policy_dto(current),
                }),
            )
                .into_response(),
            Self::Negative => error(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                Some(self.to_string()),
            ),
        }
    }
}

const fn policy_dto(value: GuardOverrides) -> dto::LoopGuardPolicy {
    dto::LoopGuardPolicy {
        warning: value.warning,
        hard_stop: value.hard_stop,
    }
}

pub(super) fn effective_guard(
    value: EffectiveGuard,
    anchor: dto::LoopGuardSource,
) -> dto::EffectiveLoopGuard {
    let threshold = |threshold: Threshold| dto::LoopGuardThreshold {
        value: threshold.value,
        source: match threshold.source {
            ThresholdSource::System => dto::LoopGuardSource::System,
            ThresholdSource::Organization => dto::LoopGuardSource::Organization,
            ThresholdSource::Workspace => dto::LoopGuardSource::Workspace,
            ThresholdSource::Anchor => anchor,
        },
    };
    dto::EffectiveLoopGuard {
        warning: threshold(value.warning),
        hard_stop: threshold(value.hard_stop),
    }
}

pub(super) const fn task_dto(task: crate::dispatch::TaskObservation) -> dto::TaskObservation {
    use crate::dispatch::TaskStatus;
    dto::TaskObservation {
        delivery_id: task.delivery_id,
        observed_at: task.observed_at,
        route_resolution: task.route_resolution,
        intervention_reason: task.intervention_reason,
        status: match task.status {
            TaskStatus::Queued => dto::TaskStatus::Queued,
            TaskStatus::Running => dto::TaskStatus::Running,
            TaskStatus::Succeeded => dto::TaskStatus::Succeeded,
            TaskStatus::Failed => dto::TaskStatus::Failed,
            TaskStatus::Superseded => dto::TaskStatus::Superseded,
            TaskStatus::Unknown => dto::TaskStatus::Unknown,
        },
    }
}

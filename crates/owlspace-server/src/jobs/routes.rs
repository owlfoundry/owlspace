use axum::{
    Json, Router,
    body::Bytes,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use owlspace_types::{InternalJobResponse, InternalTickRequest};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use super::{DueJobRun, JobError, JobRunner, record_next_wake_at, wake::format_deadline};
use crate::config::SecretValue;

pub(crate) fn job_routes(runner: JobRunner, secret: &SecretValue) -> Router {
    private_routes(
        Router::new()
            .route("/internal/jobs/tick", post(tick))
            .route("/internal/jobs/maintenance", post(maintenance))
            .with_state(runner),
        secret,
    )
}

pub(crate) fn private_routes(router: Router, secret: &SecretValue) -> Router {
    let verifier: [u8; 32] = Sha256::digest(secret.expose()).into();
    router.route_layer(middleware::from_fn_with_state(verifier, require_secret))
}

pub(crate) fn is_bearer_token(value: &str) -> bool {
    let token = value.trim_end_matches('=');
    !token.is_empty()
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~+/".contains(&byte))
}

async fn require_secret(
    State(verifier): State<[u8; 32]>,
    request: Request,
    next: Next,
) -> Response {
    let mut authorization = request.headers().get_all(header::AUTHORIZATION).iter();
    let supplied = authorization.next().and_then(|value| {
        let (scheme, token) = value.to_str().ok()?.split_once(' ')?;
        let token = token.trim_start_matches(' ');
        (scheme.eq_ignore_ascii_case("Bearer")
            && !token.is_empty()
            && token
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && byte != b','))
        .then_some(token)
    });
    if authorization.next().is_none()
        && supplied.is_some_and(|token| bool::from(verifier.ct_eq(&Sha256::digest(token))))
    {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response()
    }
}

fn batch_request(body: &Bytes) -> Result<Option<u32>, (StatusCode, &'static str)> {
    if body.is_empty() {
        return Ok(None);
    }
    Json::<Option<InternalTickRequest>>::from_bytes(body)
        .map(|Json(request)| request.and_then(|request| request.max_batch_size))
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid job request"))
}

async fn tick(State(runner): State<JobRunner>, body: Bytes) -> Response {
    match batch_request(&body) {
        Ok(batch) => {
            // The external scheduler can time out while a provider attempt is
            // settling. Core owns that admitted work, not the HTTP connection.
            let task = tokio::spawn(async move { runner.run_due_jobs(batch).await });
            match task.await {
                Ok(result) => job_response(result),
                Err(error) => {
                    tracing::warn!(%error, "Core tick task failed");
                    StatusCode::SERVICE_UNAVAILABLE.into_response()
                }
            }
        }
        Err(error) => error.into_response(),
    }
}

async fn maintenance(State(runner): State<JobRunner>, body: Bytes) -> Response {
    match batch_request(&body) {
        Ok(batch) => job_response(runner.run_maintenance(batch).await),
        Err(error) => error.into_response(),
    }
}

fn job_response(result: Result<DueJobRun, JobError>) -> Response {
    match result {
        Ok(run) => {
            let next_wake_at = run.next_wake_at.and_then(format_deadline);
            if run.next_wake_at.is_some() && next_wake_at.is_none() {
                tracing::warn!("Core job deadline is outside the RFC 3339 range");
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let mut response = Json(InternalJobResponse {
                processed: run.processed,
                next_wake_at,
            })
            .into_response();
            if let Some(deadline) = run.next_wake_at {
                record_next_wake_at(&mut response, deadline);
            }
            response
        }
        Err(JobError::InvalidBatchSize) => {
            (StatusCode::BAD_REQUEST, "max_batch_size must be positive").into_response()
        }
        Err(error) if error.maintenance_wake().is_some() => {
            tracing::warn!(%error, "Core job operation failed with a pending maintenance wake");
            let mut response = (StatusCode::SERVICE_UNAVAILABLE, error.to_string()).into_response();
            if let Some(deadline) = error.maintenance_wake() {
                record_next_wake_at(&mut response, deadline);
            }
            response
        }
        Err(error) => {
            tracing::warn!(%error, "Core job pass failed");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
    }
}

use axum::{
    Json,
    extract::{FromRequestParts, Path},
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, de::DeserializeOwned};
use uuid::Uuid;

use super::{AGENT_PREFIX, AuthError, AuthService, Credential, dto, error};
use crate::{
    auth::{
        BearerSurface,
        channels::read::message_dto,
        extract::{ApiJson, ApiQuery, invalid_request},
        feed::Feed,
        kanban::read::category_dto,
    },
    authority::WorkspaceScope,
    dispatch::{
        self, AttemptFence, ClaimFence, CompletionOutcome, DeliveryError, Dispatch, HeldClaim,
    },
};

#[derive(Deserialize)]
struct DeliveryPath {
    org: Uuid,
    workspace: Uuid,
    delivery: Uuid,
}

pub(super) struct Context {
    path: DeliveryPath,
    bearer: String,
    dispatch: Dispatch,
}

impl FromRequestParts<AuthService> for Context {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, auth: &AuthService) -> Result<Self, Response> {
        let Credential::Machine(bearer) = Credential::from_request_parts(parts, auth)
            .await
            .map_err(IntoResponse::into_response)?
        else {
            return Err(AuthError::Unauthorized.into_response());
        };
        if !bearer.starts_with(AGENT_PREFIX) {
            return Err(AuthError::Unauthorized.into_response());
        }
        let Path(path) = Path::from_request_parts(parts, auth)
            .await
            .map_err(|err| invalid_request(err.status(), err.body_text()))?;
        let feed = parts
            .extensions
            .get::<Feed>()
            .ok_or_else(|| AuthError::Internal.into_response())?;
        Ok(Self {
            path,
            bearer,
            dispatch: feed.jobs.dispatch().clone(),
        })
    }
}

impl Context {
    const fn attempt(&self, attempt_generation: i64) -> AttemptFence {
        AttemptFence {
            workspace: WorkspaceScope {
                organization_id: self.path.org,
                workspace_id: self.path.workspace,
            },
            delivery_id: self.path.delivery,
            attempt_generation,
        }
    }

    const fn fence(&self, body: &dto::DeliveryClaimFence) -> ClaimFence {
        ClaimFence {
            attempt: self.attempt(body.attempt_generation),
            claim_generation: body.claim_generation,
            carrier_epoch: Some(body.carrier_epoch),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct ChannelDeliveryPath {
    org: Uuid,
    workspace: Uuid,
    channel: Uuid,
    delivery: Uuid,
}

pub(super) async fn retry_channel(
    credential: Credential,
    axum::Extension(feed): axum::Extension<Feed>,
    Path(path): Path<ChannelDeliveryPath>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<dto::RetryChannelDeliveryReceipt>), DeliveryError> {
    use crate::channels::Caller;
    let caller = match &credential {
        Credential::Browser(session) => Caller::Session(session),
        Credential::Machine(bearer) if bearer.starts_with(AGENT_PREFIX) => {
            return Err(crate::authority::AuthorityError::Denied.into());
        }
        Credential::Machine(bearer) => Caller::Delegated(bearer, BearerSurface::Machine),
    };
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|key| (1..=255).contains(&key.len()))
        .ok_or(AuthError::Invalid)?;
    let delivery_id = feed
        .jobs
        .dispatch()
        .retry_channel_delivery(
            WorkspaceScope {
                organization_id: path.org,
                workspace_id: path.workspace,
            },
            caller,
            path.channel,
            path.delivery,
            key,
        )
        .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(dto::RetryChannelDeliveryReceipt { delivery_id }),
    ))
}

pub(super) async fn claim(
    ctx: Context,
    ApiJson(body): ApiJson<dto::ClaimDelivery>,
) -> Result<Json<dto::DeliveryClaim>, DeliveryError> {
    let result = ctx
        .dispatch
        .claim_from_carrier(
            &ctx.bearer,
            ctx.attempt(body.attempt_generation),
            body.applied_binding_version,
            body.carrier_epoch,
        )
        .await?;
    Ok(Json(match result {
        dispatch::Claim::Held { lease, input } => dto::DeliveryClaim::Held {
            lease: lease_dto(lease),
            input: input_dto(input)?,
        },
        dispatch::Claim::Redundant => dto::DeliveryClaim::Redundant,
    }))
}

pub(super) async fn input(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::ReadDeliveryInput>,
) -> Result<Json<dto::DeliveryInput>, DeliveryError> {
    let input = ctx
        .dispatch
        .read_claim_input(
            &ctx.bearer,
            ClaimFence {
                attempt: ctx.attempt(query.attempt_generation),
                claim_generation: query.claim_generation,
                carrier_epoch: Some(query.carrier_epoch),
            },
            query.cursor,
        )
        .await?;
    Ok(Json(input_dto(input)?))
}

pub(super) async fn reconcile(
    ctx: Context,
    ApiJson(body): ApiJson<dto::ReconcileDelivery>,
) -> Result<Json<dto::DeliveryReconciliation>, DeliveryError> {
    let result = ctx
        .dispatch
        .reconcile(&ctx.bearer, ctx.attempt(body.attempt_generation))
        .await?;
    Ok(Json(match result {
        dispatch::Reconciliation::Claimable => dto::DeliveryReconciliation::Claimable,
        dispatch::Reconciliation::HeldByCaller(lease) => {
            dto::DeliveryReconciliation::HeldByCaller {
                lease: lease_dto(lease),
            }
        }
        dispatch::Reconciliation::TerminalOrSuperseded => {
            dto::DeliveryReconciliation::TerminalOrSuperseded
        }
    }))
}

pub(super) async fn renew(
    ctx: Context,
    ApiJson(body): ApiJson<dto::RenewDelivery>,
) -> Result<Json<dto::DeliveryLease>, DeliveryError> {
    let lease = ctx
        .dispatch
        .renew(&ctx.bearer, ctx.fence(&body.fence), body.running)
        .await?;
    Ok(Json(lease_dto(lease)))
}

pub(super) async fn report(
    ctx: Context,
    ApiJson(body): ApiJson<dto::DeliveryReportRequest>,
) -> Result<StatusCode, DeliveryError> {
    ctx.dispatch
        .report(&ctx.bearer, ctx.fence(&body.fence), body.route_resolution)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn complete(
    ctx: Context,
    ApiJson(body): ApiJson<dto::CompleteDelivery>,
) -> Result<Json<dto::DeliveryCompletion>, DeliveryError> {
    let outcome = match body.outcome {
        dto::DeliveryOutcome::Succeeded => CompletionOutcome::Succeeded,
        dto::DeliveryOutcome::Failed => CompletionOutcome::Failed,
    };
    let completion = ctx
        .dispatch
        .complete(
            &ctx.bearer,
            ctx.fence(&body.fence),
            body.terminal_operation_id,
            outcome,
        )
        .await?;
    Ok(Json(dto::DeliveryCompletion {
        outcome: match completion.outcome {
            CompletionOutcome::Succeeded => dto::DeliveryOutcome::Succeeded,
            CompletionOutcome::Failed => dto::DeliveryOutcome::Failed,
        },
        gate_id: completion.gate_id,
    }))
}

const fn lease_dto(lease: HeldClaim) -> dto::DeliveryLease {
    dto::DeliveryLease {
        claim_generation: lease.claim_generation,
        lease_until: lease.lease_until,
        run_fence: lease.run_fence,
    }
}

pub(crate) fn input_dto(
    input: dispatch::DeliveryInput,
) -> Result<dto::DeliveryInput, DeliveryError> {
    Ok(match input {
        dispatch::DeliveryInput::Automation(input) => dto::DeliveryInput::Automation(input),
        dispatch::DeliveryInput::Card(c) => {
            dto::DeliveryInput::Card(Box::new(dto::DeliveryCardInput {
                card_id: c.card_id,
                board_id: c.board_id,
                category: category_dto(c.category),
                revision: c.revision,
                title: c.title,
                description_preview: c.description_preview,
                source: dto::DeliverySourceInput {
                    kind: c.source.kind,
                    id: c.source.id,
                    revision: c.source.revision,
                    latest_input_id: c.source.latest_input_id,
                    latest_input_seq: c.source.latest_input_seq,
                },
                triggering_comment: c.triggering_comment.map(decode).transpose()?,
                priority: c.priority.into(),
                parent_card: c.parent_card.map(decode).transpose()?,
                milestone: c.milestone.map(decode).transpose()?,
                labels: c.labels.into_iter().map(decode).collect::<Result<_, _>>()?,
                open_gate: c.open_gate.map(decode).transpose()?,
                prerequisites: c
                    .prerequisites
                    .into_iter()
                    .map(decode)
                    .collect::<Result<_, _>>()?,
                context: c.context,
            }))
        }
        dispatch::DeliveryInput::Channel(c) => {
            dto::DeliveryInput::Channel(Box::new(channel_input_dto(*c)?))
        }
    })
}

fn decode<T: DeserializeOwned>(value: serde_json::Value) -> Result<T, DeliveryError> {
    serde_json::from_value(value).map_err(|error| {
        tracing::error!(%error, "invalid persisted delivery input projection");
        AuthError::Internal.into()
    })
}

fn channel_input_dto(
    c: dispatch::ChannelInput,
) -> Result<dto::DeliveryChannelInput, DeliveryError> {
    Ok(dto::DeliveryChannelInput {
        channel_id: c.channel_id,
        thread_epoch: c.thread_epoch,
        from_seq: c.from_seq,
        to_seq: c.to_seq,
        triggering_message: c.triggering_message.map(channel_message_dto).transpose()?,
        messages: c
            .messages
            .into_iter()
            .map(channel_message_dto)
            .collect::<Result<_, _>>()?,
        omitted_after_seq: c.omitted_after_seq,
        context: c.context,
    })
}

pub(crate) fn channel_message_dto(
    row: dispatch::ChannelMessage,
) -> Result<dto::DeliveryChannelMessage, DeliveryError> {
    Ok(dto::DeliveryChannelMessage {
        message: message_dto(row.message)?,
        attachments: row
            .attachments
            .into_iter()
            .filter(|file| file.available)
            .map(|file| dto::DeliveryChatFile {
                id: file.id,
                filename: file.filename,
                size_bytes: file.size_bytes,
                content_type: file.content_type,
                created_at: file.created_at,
            })
            .collect(),
    })
}

impl IntoResponse for DeliveryError {
    fn into_response(self) -> Response {
        match self {
            Self::Credential(err) => err.into_response(),
            Self::Authority(err) => AuthError::from(err).into_response(),
            Self::Database(err) => AuthError::from(err).into_response(),
            Self::Card(err) => err.into_response(),
            Self::Channel(err) => err.into_response(),
            Self::NotFound => AuthError::NotFound.into_response(),
            Self::Stale => error(StatusCode::CONFLICT, "stale_delivery", None),
            Self::RoutingStale => error(StatusCode::CONFLICT, "routing_stale", None),
            Self::TerminalConflict => {
                error(StatusCode::CONFLICT, "terminal_operation_conflict", None)
            }
            Self::RetryConflict => error(StatusCode::CONFLICT, "delivery_not_retryable", None),
            Self::RateLimited => error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", None),
            Self::InvalidPage => error(StatusCode::BAD_REQUEST, "invalid_cursor", None),
            Self::ContextObservationLimit => error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "context_observation_limit",
                None,
            ),
            Self::BindingStale { current } => (
                StatusCode::CONFLICT,
                Json(dto::ClaimDeliveryConflict {
                    code: "binding_stale".into(),
                    message: None,
                    current_binding_version: Some(current),
                }),
            )
                .into_response(),
        }
    }
}

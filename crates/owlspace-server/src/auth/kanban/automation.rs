use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use owlspace_types::automation as dto;
use uuid::Uuid;

use super::{ApiJson, ApiQuery, AuthError, AuthService, Context, idempotency_key};
use crate::{
    authority::AuthorityError,
    automation::{
        self, AutomationError, Revision, State,
        calendar::Timing,
        schedules::{self, Schedules},
        triggers::{self, EventTriggers},
    },
};

type Result<T> = std::result::Result<T, AutomationError>;

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route("/schedules", get(list_schedules).post(create_schedule))
        .route(
            "/schedules/{schedule}",
            get(get_schedule)
                .patch(update_schedule)
                .delete(delete_schedule),
        )
        .route("/schedules/{schedule}/pause", post(pause_schedule))
        .route("/schedules/{schedule}/resume", post(resume_schedule))
        .route("/schedules/{schedule}/runs", get(list_schedule_runs))
        .route("/schedule-runs/{run}", get(get_schedule_run))
        .route(
            "/event-triggers",
            get(list_event_triggers).post(create_event_trigger),
        )
        .route(
            "/event-triggers/{trigger}",
            get(get_event_trigger)
                .patch(update_event_trigger)
                .delete(delete_event_trigger),
        )
        .route("/event-triggers/{trigger}/pause", post(pause_event_trigger))
        .route(
            "/event-triggers/{trigger}/resume",
            post(resume_event_trigger),
        )
        .route("/event-triggers/{trigger}/runs", get(list_trigger_runs))
        .route("/trigger-runs/{run}", get(get_trigger_run))
}

impl IntoResponse for AutomationError {
    fn into_response(self) -> Response {
        match self {
            Self::Authority(AuthorityError::IdempotencyConflict) => {
                AuthError::Conflict.into_response()
            }
            Self::Authority(error) => AuthError::from(error).into_response(),
            Self::Credential(error) => error.into_response(),
            Self::Database(error) => AuthError::from(error).into_response(),
            Self::NotFound => AuthError::NotFound.into_response(),
            Self::Revision { current } => (
                StatusCode::CONFLICT,
                Json(dto::AutomationConflict::StaleRevision {
                    message: self.to_string(),
                    current_revision: current,
                }),
            )
                .into_response(),
            Self::QuotaExceeded {
                metric,
                limit,
                current,
            } => (
                StatusCode::CONFLICT,
                Json(dto::AutomationConflict::QuotaExceeded {
                    scope: "workspace".into(),
                    metric: metric.into(),
                    limit: i64::from(limit),
                    current: Some(current),
                }),
            )
                .into_response(),
            Self::Invalid(_) | Self::Calendar(_) => {
                super::invalid_request(StatusCode::BAD_REQUEST, self.to_string())
            }
        }
    }
}

fn key(headers: &HeaderMap) -> Result<&str> {
    idempotency_key(headers).map_err(|_| AutomationError::Invalid("Idempotency-Key is required"))
}

fn id(value: Option<Uuid>) -> Result<Uuid> {
    value.ok_or(AutomationError::NotFound)
}

const fn receipt(revision: Revision) -> Json<dto::AutomationRevision> {
    Json(dto::AutomationRevision {
        id: revision.id,
        revision: revision.revision,
    })
}

const fn state(value: State) -> dto::AutomationState {
    match value {
        State::Active => dto::AutomationState::Active,
        State::Paused => dto::AutomationState::Paused,
        State::Completed => dto::AutomationState::Completed,
        State::Deleted => dto::AutomationState::Deleted,
    }
}

impl From<dto::ScheduleTiming> for Timing {
    fn from(value: dto::ScheduleTiming) -> Self {
        match value {
            dto::ScheduleTiming::Once { once_at } => Self::Once { once_at },
            dto::ScheduleTiming::Interval { interval_seconds } => {
                Self::Interval { interval_seconds }
            }
            dto::ScheduleTiming::Cron { cron_expr } => Self::Cron { cron_expr },
        }
    }
}

impl From<Timing> for dto::ScheduleTiming {
    fn from(value: Timing) -> Self {
        match value {
            Timing::Once { once_at } => Self::Once { once_at },
            Timing::Interval { interval_seconds } => Self::Interval { interval_seconds },
            Timing::Cron { cron_expr } => Self::Cron { cron_expr },
        }
    }
}

impl From<dto::ScheduleFields> for schedules::ScheduleFields {
    fn from(value: dto::ScheduleFields) -> Self {
        Self {
            name: value.name,
            timing: value.timing.into(),
            timezone: value.timezone,
            prompt: value.prompt,
            board_id: value.board_id,
            card_id: value.card_id,
            target_agent_ids: value.target_agent_ids,
            failure_limit: value.failure_limit,
        }
    }
}

impl From<schedules::Schedule> for dto::Schedule {
    fn from(value: schedules::Schedule) -> Self {
        let timing = value.timing().into();
        Self {
            id: value.id,
            revision: value.revision,
            state: state(value.state),
            authorizer_account_id: value.authorizer_account_id,
            authorizer_principal_id: value.authorizer_principal_id,
            created_at: value.created_at,
            updated_at: value.updated_at,
            next_run_at: value.next_run_at,
            retry_at: value.retry_at,
            consecutive_failures: value.consecutive_failures,

            fields: dto::ScheduleFields {
                name: value.name,
                timing,
                timezone: value.timezone,
                prompt: value.prompt,
                board_id: value.board_id,
                card_id: value.card_id,
                target_agent_ids: value.target_agent_ids,
                failure_limit: value.failure_limit,
            },
        }
    }
}

impl From<schedules::ScheduleRun> for dto::ScheduleRun {
    fn from(value: schedules::ScheduleRun) -> Self {
        Self {
            id: value.id,
            schedule_id: value.schedule_id,
            schedule_revision: value.schedule_revision,
            scheduled_for: value.scheduled_for,
            state: value.state,
            selected_agent_id: value.selected_agent_id,
            prompt: value.prompt,
            board_id: value.board_id,
            card_id: value.card_id,
            authorizer_account_id: value.authorizer_account_id,
            authorizer_principal_id: value.authorizer_principal_id,
            correlation_id: value.correlation_id,
            reason: value.reason,
            retry_at: value.retry_at,
            created_at: value.created_at,
            updated_at: value.updated_at,
            terminal_at: value.terminal_at,
        }
    }
}

async fn list_schedules(ctx: Context) -> Result<Json<Vec<dto::Schedule>>> {
    Ok(Json(
        Schedules::new(&ctx.auth)
            .list(ctx.scope, ctx.caller())
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

async fn get_schedule(ctx: Context) -> Result<Json<dto::Schedule>> {
    Ok(Json(
        Schedules::new(&ctx.auth)
            .get(ctx.scope, ctx.caller(), id(ctx.path.schedule)?)
            .await?
            .into(),
    ))
}

async fn list_schedule_runs(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::RunHistoryQuery>,
) -> Result<Json<dto::ScheduleRunHistory>> {
    let page = Schedules::new(&ctx.auth)
        .list_runs(ctx.scope, ctx.caller(), id(ctx.path.schedule)?, &query)
        .await?;
    Ok(Json(dto::ScheduleRunHistory {
        runs: page.runs.into_iter().map(Into::into).collect(),
        next_cursor: page.next_cursor,
    }))
}

async fn get_schedule_run(ctx: Context) -> Result<Json<dto::ScheduleRun>> {
    Ok(Json(
        Schedules::new(&ctx.auth)
            .run_by_id(ctx.scope, ctx.caller(), id(ctx.path.run)?)
            .await?
            .into(),
    ))
}

async fn create_schedule(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(fields): ApiJson<dto::ScheduleFields>,
) -> Result<(StatusCode, Json<dto::AutomationRevision>)> {
    let revision = Schedules::new(&ctx.auth)
        .create(ctx.scope, ctx.caller(), &fields.into(), key(&headers)?)
        .await?;
    Ok((StatusCode::CREATED, receipt(revision)))
}

async fn update_schedule(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::UpdateSchedule>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.schedule)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        Schedules::new(&ctx.auth)
            .update(
                ctx.scope,
                ctx.caller(),
                revision,
                &body.fields.into(),
                key(&headers)?,
            )
            .await?,
    ))
}

async fn pause_schedule(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::AutomationFence>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.schedule)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        Schedules::new(&ctx.auth)
            .pause(ctx.scope, ctx.caller(), revision, key(&headers)?)
            .await?,
    ))
}

async fn resume_schedule(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::AutomationFence>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.schedule)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        Schedules::new(&ctx.auth)
            .resume(ctx.scope, ctx.caller(), revision, key(&headers)?)
            .await?,
    ))
}

async fn delete_schedule(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::AutomationFence>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.schedule)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        Schedules::new(&ctx.auth)
            .delete(ctx.scope, ctx.caller(), revision, key(&headers)?)
            .await?,
    ))
}

impl From<dto::EventTriggerFields> for triggers::EventTriggerFields {
    fn from(value: dto::EventTriggerFields) -> Self {
        Self {
            name: value.name,
            board_id: value.board_id,
            event_type: value.event_type,
            to_column_id: value.to_column_id,
            instructions: value.instructions,
            target_agent_ids: value.target_agent_ids,
        }
    }
}

impl From<triggers::EventTrigger> for dto::EventTrigger {
    fn from(value: triggers::EventTrigger) -> Self {
        Self {
            id: value.id,
            revision: value.revision,
            state: state(value.state),
            authorizer_account_id: value.authorizer_account_id,
            authorizer_principal_id: value.authorizer_principal_id,
            created_at: value.created_at,
            updated_at: value.updated_at,

            fields: dto::EventTriggerFields {
                name: value.name,
                board_id: value.board_id,
                event_type: value.event_type,
                to_column_id: value.to_column_id,
                instructions: value.instructions,
                target_agent_ids: value.target_agent_ids,
            },
        }
    }
}

impl From<triggers::TriggerRun> for dto::TriggerRun {
    fn from(mut value: triggers::TriggerRun) -> Self {
        automation::redact_source_event(&mut value.source_event_payload);
        Self {
            id: value.id,
            trigger_id: value.trigger_id,
            trigger_revision: value.trigger_revision,
            source_event_id: value.source_event_id,
            source_event_type: value.source_event_type,
            source_event_payload: value.source_event_payload,
            source_actor_kind: value.source_actor_kind,
            source_actor_account_id: value.source_actor_account_id,
            source_actor_principal_id: value.source_actor_principal_id,
            state: value.state,
            selected_agent_id: value.selected_agent_id,
            instructions: value.instructions,
            board_id: value.board_id,
            card_id: value.card_id,
            authorizer_account_id: value.authorizer_account_id,
            authorizer_principal_id: value.authorizer_principal_id,
            correlation_id: value.correlation_id,
            causation_id: value.causation_id,
            reason: value.reason,
            retry_at: value.retry_at,
            created_at: value.created_at,
            updated_at: value.updated_at,
            terminal_at: value.terminal_at,
        }
    }
}

async fn list_event_triggers(ctx: Context) -> Result<Json<Vec<dto::EventTrigger>>> {
    Ok(Json(
        EventTriggers::new(&ctx.auth)
            .list(ctx.scope, ctx.caller())
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

async fn get_event_trigger(ctx: Context) -> Result<Json<dto::EventTrigger>> {
    Ok(Json(
        EventTriggers::new(&ctx.auth)
            .get(ctx.scope, ctx.caller(), id(ctx.path.trigger)?)
            .await?
            .into(),
    ))
}

async fn list_trigger_runs(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::RunHistoryQuery>,
) -> Result<Json<dto::TriggerRunHistory>> {
    let page = EventTriggers::new(&ctx.auth)
        .list_runs(ctx.scope, ctx.caller(), id(ctx.path.trigger)?, &query)
        .await?;
    Ok(Json(dto::TriggerRunHistory {
        runs: page.runs.into_iter().map(Into::into).collect(),
        next_cursor: page.next_cursor,
    }))
}

async fn get_trigger_run(ctx: Context) -> Result<Json<dto::TriggerRun>> {
    Ok(Json(
        EventTriggers::new(&ctx.auth)
            .run_by_id(ctx.scope, ctx.caller(), id(ctx.path.run)?)
            .await?
            .into(),
    ))
}

async fn create_event_trigger(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(fields): ApiJson<dto::EventTriggerFields>,
) -> Result<(StatusCode, Json<dto::AutomationRevision>)> {
    let revision = EventTriggers::new(&ctx.auth)
        .create(ctx.scope, ctx.caller(), &fields.into(), key(&headers)?)
        .await?;
    Ok((StatusCode::CREATED, receipt(revision)))
}

async fn update_event_trigger(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::UpdateEventTrigger>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.trigger)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        EventTriggers::new(&ctx.auth)
            .update(
                ctx.scope,
                ctx.caller(),
                revision,
                &body.fields.into(),
                key(&headers)?,
            )
            .await?,
    ))
}

async fn pause_event_trigger(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::AutomationFence>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.trigger)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        EventTriggers::new(&ctx.auth)
            .pause(ctx.scope, ctx.caller(), revision, key(&headers)?)
            .await?,
    ))
}

async fn resume_event_trigger(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::AutomationFence>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.trigger)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        EventTriggers::new(&ctx.auth)
            .resume(ctx.scope, ctx.caller(), revision, key(&headers)?)
            .await?,
    ))
}

async fn delete_event_trigger(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::AutomationFence>,
) -> Result<Json<dto::AutomationRevision>> {
    let revision = Revision {
        id: id(ctx.path.trigger)?,
        revision: body.expected_revision,
    };
    Ok(receipt(
        EventTriggers::new(&ctx.auth)
            .delete(ctx.scope, ctx.caller(), revision, key(&headers)?)
            .await?,
    ))
}

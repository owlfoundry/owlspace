use owlspace_types::automation as dto;
use serde::Serialize;
use uuid::Uuid;

use crate::{WorkspaceClient, transport::endpoint};

#[derive(Clone, Debug, Default, Serialize)]
pub struct RunQuery<'a> {
    pub limit: Option<u32>,
    pub cursor: Option<&'a str>,
}

impl<C> WorkspaceClient<C> {
    endpoint!(list_schedules() -> Vec<dto::Schedule>, General, json, GET, "/schedules");
    endpoint!(
        get_schedule(schedule: Uuid) -> dto::Schedule,
        General,
        json,
        GET,
        format!("/schedules/{schedule}")
    );
    endpoint!(
        list_schedule_runs(schedule: Uuid, page: &RunQuery<'_>) -> dto::ScheduleRunHistory,
        General,
        json,
        GET,
        format!("/schedules/{schedule}/runs"),
        query(page)
    );
    endpoint!(
        get_schedule_run(run: Uuid) -> dto::ScheduleRun,
        General,
        json,
        GET,
        format!("/schedule-runs/{run}")
    );
    endpoint!(
        create_schedule(key: &str, request: &dto::ScheduleFields) -> dto::AutomationRevision,
        General,
        json,
        POST,
        "/schedules",
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        update_schedule(
            schedule: Uuid,
            key: &str,
            request: &dto::UpdateSchedule,
        ) -> dto::AutomationRevision,
        General,
        json,
        PATCH,
        format!("/schedules/{schedule}"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        delete_schedule(
            schedule: Uuid,
            key: &str,
            request: &dto::AutomationFence,
        ) -> dto::AutomationRevision,
        General,
        json,
        DELETE,
        format!("/schedules/{schedule}"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        pause_schedule(
            schedule: Uuid,
            key: &str,
            request: &dto::AutomationFence,
        ) -> dto::AutomationRevision,
        General,
        json,
        POST,
        format!("/schedules/{schedule}/pause"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        resume_schedule(
            schedule: Uuid,
            key: &str,
            request: &dto::AutomationFence,
        ) -> dto::AutomationRevision,
        General,
        json,
        POST,
        format!("/schedules/{schedule}/resume"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(list_event_triggers() -> Vec<dto::EventTrigger>, General, json, GET, "/event-triggers");
    endpoint!(
        get_event_trigger(trigger: Uuid) -> dto::EventTrigger,
        General,
        json,
        GET,
        format!("/event-triggers/{trigger}")
    );
    endpoint!(
        list_trigger_runs(trigger: Uuid, page: &RunQuery<'_>) -> dto::TriggerRunHistory,
        General,
        json,
        GET,
        format!("/event-triggers/{trigger}/runs"),
        query(page)
    );
    endpoint!(
        get_trigger_run(run: Uuid) -> dto::TriggerRun,
        General,
        json,
        GET,
        format!("/trigger-runs/{run}")
    );
    endpoint!(
        create_event_trigger(
            key: &str,
            request: &dto::EventTriggerFields,
        ) -> dto::AutomationRevision,
        General,
        json,
        POST,
        "/event-triggers",
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        update_event_trigger(
            trigger: Uuid,
            key: &str,
            request: &dto::UpdateEventTrigger,
        ) -> dto::AutomationRevision,
        General,
        json,
        PATCH,
        format!("/event-triggers/{trigger}"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        delete_event_trigger(
            trigger: Uuid,
            key: &str,
            request: &dto::AutomationFence,
        ) -> dto::AutomationRevision,
        General,
        json,
        DELETE,
        format!("/event-triggers/{trigger}"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        pause_event_trigger(
            trigger: Uuid,
            key: &str,
            request: &dto::AutomationFence,
        ) -> dto::AutomationRevision,
        General,
        json,
        POST,
        format!("/event-triggers/{trigger}/pause"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        resume_event_trigger(
            trigger: Uuid,
            key: &str,
            request: &dto::AutomationFence,
        ) -> dto::AutomationRevision,
        General,
        json,
        POST,
        format!("/event-triggers/{trigger}/resume"),
        header("Idempotency-Key", key),
        json(request)
    );
}

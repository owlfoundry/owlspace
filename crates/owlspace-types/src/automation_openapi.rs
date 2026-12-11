use utoipa::OpenApi;

use crate::{auth::AuthFailure, automation as dto};

macro_rules! read {
    ($name:ident, $path:literal, [$($security:tt)*], ($($path_param:tt),*), $result:ty) => {
        #[utoipa::path(
            get, path = $path, operation_id = stringify!($name), tag = "Automation",
            security($($security)*),
            params(("org" = Uuid, Path), ("workspace" = Uuid, Path) $(, $path_param)*),
            responses((status = 200, body = $result), (status = "default", body = AuthFailure))
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! write {
    ($name:ident, $method:ident $path:literal, [$($security:tt)*], ($($path_param:tt),*), $body:ty, $status:literal) => {
        #[utoipa::path(
            $method, path = $path, operation_id = stringify!($name), tag = "Automation",
            security($($security)*),
            params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("Idempotency-Key" = String, Header) $(, $path_param)*),
            request_body = $body,
            responses(
                (status = $status, body = dto::AutomationRevision, headers(("X-OwlSpace-Next-Wake-At" = String, description = "Earliest affected deadline when a schedule is armed"))),
                (status = 409, body = dto::AutomationConflict),
                (status = "default", body = AuthFailure)
            )
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! workspace {
    ($read:tt, $write:tt) => {
        use super::{AuthFailure, OpenApi, dto};

        read!(list_schedules, "/schedules", $read, (), Vec<dto::Schedule>);
        read!(get_schedule, "/schedules/{schedule}", $read, (("schedule" = Uuid, Path)), dto::Schedule);
        read!(list_schedule_runs, "/schedules/{schedule}/runs", $read, (("schedule" = Uuid, Path), ("limit" = Option<u32>, Query, minimum = 1, maximum = 100), ("cursor" = Option<String>, Query)), dto::ScheduleRunHistory);
        read!(get_schedule_run, "/schedule-runs/{run}", $read, (("run" = Uuid, Path)), dto::ScheduleRun);
        write!(create_schedule, post "/schedules", $write, (), dto::ScheduleFields, 201);
        write!(update_schedule, patch "/schedules/{schedule}", $write, (("schedule" = Uuid, Path)), dto::UpdateSchedule, 200);
        write!(delete_schedule, delete "/schedules/{schedule}", $write, (("schedule" = Uuid, Path)), dto::AutomationFence, 200);
        write!(pause_schedule, post "/schedules/{schedule}/pause", $write, (("schedule" = Uuid, Path)), dto::AutomationFence, 200);
        write!(resume_schedule, post "/schedules/{schedule}/resume", $write, (("schedule" = Uuid, Path)), dto::AutomationFence, 200);

        read!(list_event_triggers, "/event-triggers", $read, (), Vec<dto::EventTrigger>);
        read!(get_event_trigger, "/event-triggers/{trigger}", $read, (("trigger" = Uuid, Path)), dto::EventTrigger);
        read!(list_trigger_runs, "/event-triggers/{trigger}/runs", $read, (("trigger" = Uuid, Path), ("limit" = Option<u32>, Query, minimum = 1, maximum = 100), ("cursor" = Option<String>, Query)), dto::TriggerRunHistory);
        read!(get_trigger_run, "/trigger-runs/{run}", $read, (("run" = Uuid, Path)), dto::TriggerRun);
        write!(create_event_trigger, post "/event-triggers", $write, (), dto::EventTriggerFields, 201);
        write!(update_event_trigger, patch "/event-triggers/{trigger}", $write, (("trigger" = Uuid, Path)), dto::UpdateEventTrigger, 200);
        write!(delete_event_trigger, delete "/event-triggers/{trigger}", $write, (("trigger" = Uuid, Path)), dto::AutomationFence, 200);
        write!(pause_event_trigger, post "/event-triggers/{trigger}/pause", $write, (("trigger" = Uuid, Path)), dto::AutomationFence, 200);
        write!(resume_event_trigger, post "/event-triggers/{trigger}/resume", $write, (("trigger" = Uuid, Path)), dto::AutomationFence, 200);

        #[derive(OpenApi)]
        #[openapi(paths(
            list_schedules, get_schedule, list_schedule_runs, get_schedule_run, create_schedule,
            update_schedule, delete_schedule, pause_schedule, resume_schedule, list_event_triggers,
            get_event_trigger, list_trigger_runs, get_trigger_run, create_event_trigger,
            update_event_trigger, delete_event_trigger, pause_event_trigger, resume_event_trigger
        ))]
        pub struct WorkspaceAutomation;
    };
}

pub(super) mod browser {
    workspace!(
        [("browser_session" = [])],
        [("browser_session" = [], "origin" = [], "csrf" = [])]
    );
}

pub(super) mod machine {
    workspace!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = []), ("agent_bearer" = [])]
    );
}

use utoipa::OpenApi;

use crate::{auth::AuthFailure, discussion::RevisionConflict, dispatch as dto};

macro_rules! workspace_operation {
    ($name:ident, $method:ident $path:literal, $proof:tt, ($($param:tt),*), $responses:tt $(, $key:ident $value:tt)*) => {
        #[utoipa::path(
            $method, path = $path, operation_id = stringify!($name), tag = "Dispatch",
            security $proof, params(("org" = Uuid, Path), ("workspace" = Uuid, Path) $(, $param)*),
            responses $responses, $($key $value,)*
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! shared_mutations {
    ([$($dispatch:tt)*], [$($human:tt)*]) => {
        workspace_operation!(dispatch_card, post "/cards/{card}/dispatch", ($($dispatch)*),
            (("card" = String, Path), ("Idempotency-Key" = String, Header)),
            ((status = 200, body = dto::DispatchCardReceipt, description = "Execution Agent selected; delivery ID is null when admission is suppressed"),
             (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure),
             (status = 404, body = AuthFailure), (status = 409, body = RevisionConflict)),
            request_body (content = dto::DispatchCard));
        workspace_operation!(retry_channel_delivery, post "/channels/{channel}/deliveries/{delivery}/retry", ($($human)*),
            (("channel" = Uuid, Path), ("delivery" = Uuid, Path), ("Idempotency-Key" = String, Header, min_length = 1, max_length = 255)),
            ((status = 202, body = dto::RetryChannelDeliveryReceipt, description = "Reserved or replayed Channel delivery retry",
              headers(("X-OwlSpace-Next-Wake-At" = String, description = "Earliest affected durable deadline, in UTC RFC 3339"))),
             (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure),
             (status = 404, body = AuthFailure), (status = 409, body = AuthFailure), (status = 429, body = AuthFailure)));
        workspace_operation!(resume_card_guard, post "/cards/{card}/loop-guard/resume", ($($human)*),
            (("card" = String, Path), ("Idempotency-Key" = Option<String>, Header)),
            ((status = 204, description = "Card Loop Guard streak reset"),
             (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure),
             (status = 404, body = AuthFailure), (status = 409, body = AuthFailure)));
        workspace_operation!(resume_channel_guard, post "/channels/{channel}/loop-guard/resume", ($($human)*),
            (("channel" = Uuid, Path), ("Idempotency-Key" = Option<String>, Header)),
            ((status = 204, description = "Channel Loop Guard streak reset"),
             (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure),
             (status = 404, body = AuthFailure), (status = 409, body = AuthFailure)));
    };
}

#[utoipa::path(get, path = "/api/browser/organizations/{org}/loop-guard-policy", tag = "Dispatch",
    params(("org" = Uuid, Path)), security(("browser_session" = [])),
    responses((status = 200, body = dto::LoopGuardPolicy, description = "Organization Loop Guard overrides"),
        (status = 401, body = AuthFailure), (status = 403, body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn get_organization_loop_guard() {}

#[utoipa::path(put, path = "/api/browser/organizations/{org}/loop-guard-policy", tag = "Dispatch",
    params(("org" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body = dto::SetLoopGuardPolicy,
    responses((status = 200, body = dto::LoopGuardPolicy, description = "Organization Loop Guard overrides replaced"),
        (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure),
        (status = 409, body = dto::LoopGuardPolicyConflict)))]
#[allow(dead_code)]
pub(crate) fn set_organization_loop_guard() {}

pub(super) mod browser {
    use super::{AuthFailure, OpenApi, RevisionConflict, dto};

    shared_mutations!(
        [("browser_session" = [], "origin" = [], "csrf" = [])],
        [("browser_session" = [], "origin" = [], "csrf" = [])]
    );

    workspace_operation!(get_workspace_loop_guard, get "/loop-guard-policy", (("browser_session" = [])), (),
        ((status = 200, body = dto::LoopGuardPolicy, description = "Workspace Loop Guard overrides"),
         (status = 401, body = AuthFailure), (status = 403, body = AuthFailure)));
    workspace_operation!(set_workspace_loop_guard, put "/loop-guard-policy", (("browser_session" = [], "origin" = [], "csrf" = [])), (),
        ((status = 200, body = dto::LoopGuardPolicy, description = "Workspace Loop Guard overrides replaced"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure),
         (status = 409, body = dto::LoopGuardPolicyConflict)), request_body (content = dto::SetLoopGuardPolicy));

    #[derive(OpenApi)]
    #[openapi(paths(
        dispatch_card,
        resume_card_guard,
        resume_channel_guard,
        retry_channel_delivery,
        get_workspace_loop_guard,
        set_workspace_loop_guard
    ))]
    pub struct WorkspaceDispatch;
}

pub(super) mod machine {
    use super::{AuthFailure, OpenApi, RevisionConflict, dto};

    shared_mutations!(
        [("scoped_pat" = []), ("agent_bearer" = [])],
        [("scoped_pat" = [])]
    );

    workspace_operation!(claim_delivery, post "/deliveries/{delivery}/claim", (("agent_bearer" = [])), (("delivery" = Uuid, Path)),
        ((status = 200, body = dto::DeliveryClaim, description = "Claimed delivery and authorized input, or redundant attention"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure), (status = 404, body = AuthFailure),
         (status = 409, body = dto::ClaimDeliveryConflict)), request_body (content = dto::ClaimDelivery));
    workspace_operation!(read_delivery_input, get "/deliveries/{delivery}/input", (("agent_bearer" = [])),
        (("delivery" = Uuid, Path), ("attempt_generation" = i64, Query), ("claim_generation" = Uuid, Query),
         ("carrier_epoch" = i64, Query), ("cursor" = Option<i64>, Query, description = "Omit to re-read the first page")),
        ((status = 200, body = dto::DeliveryInput, description = "Automation input, Card projection, or page of the claim's fixed Channel input range"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 404, body = AuthFailure),
         (status = 409, body = AuthFailure)));
    workspace_operation!(reconcile_delivery, post "/deliveries/{delivery}/reconcile", (("agent_bearer" = [])), (("delivery" = Uuid, Path)),
        ((status = 200, body = dto::DeliveryReconciliation, description = "Current disposition of the addressed attempt"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 404, body = AuthFailure),
         (status = 409, description = "stale_delivery", body = AuthFailure)), request_body (content = dto::ReconcileDelivery));
    workspace_operation!(renew_delivery, post "/deliveries/{delivery}/renew", (("agent_bearer" = [])), (("delivery" = Uuid, Path)),
        ((status = 200, body = dto::DeliveryLease, description = "Renewed execution lease"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure), (status = 404, body = AuthFailure),
         (status = 409, body = AuthFailure)), request_body (content = dto::RenewDelivery));
    workspace_operation!(report_delivery, post "/deliveries/{delivery}/report", (("agent_bearer" = [])), (("delivery" = Uuid, Path)),
        ((status = 204, description = "Advisory running observation recorded"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure), (status = 404, body = AuthFailure),
         (status = 409, body = AuthFailure), (status = 422, body = AuthFailure)), request_body (content = dto::DeliveryReportRequest));
    workspace_operation!(complete_delivery, post "/deliveries/{delivery}/complete", (("agent_bearer" = [])), (("delivery" = Uuid, Path)),
        ((status = 200, body = dto::DeliveryCompletion, description = "Committed or replayed terminal disposition"),
         (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure), (status = 404, body = AuthFailure),
         (status = 409, body = AuthFailure)), request_body (content = dto::CompleteDelivery));

    #[derive(OpenApi)]
    #[openapi(paths(
        dispatch_card,
        resume_card_guard,
        resume_channel_guard,
        retry_channel_delivery,
        claim_delivery,
        read_delivery_input,
        reconcile_delivery,
        renew_delivery,
        report_delivery,
        complete_delivery
    ))]
    pub struct WorkspaceDispatch;
}

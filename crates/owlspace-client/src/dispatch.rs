use owlspace_types::{
    dispatch as dto,
    kanban::{NotifyRequest, NotifyResponse},
};
use reqwest::{Method, StatusCode};
use uuid::Uuid;

use crate::{
    AgentCredential, ClientError, ScopedPat, WorkspaceClient,
    error::Surface,
    kanban::card_segment,
    transport::{decode_json, empty, endpoint, idempotency, send},
};

pub use dto::ReadDeliveryInput as DeliveryInputQuery;

impl<C> WorkspaceClient<C> {
    endpoint!(
        dispatch_card(
            card: &str,
            key: &str,
            request: &dto::DispatchCard,
        ) -> dto::DispatchCardReceipt,
        Kanban,
        json,
        POST,
        format!("/cards/{}/dispatch", card_segment(card)?),
        header("Idempotency-Key", key),
        json(request)
    );
}

impl WorkspaceClient<ScopedPat> {
    /// Reset the Card's Loop Guard streak using human authority.
    /// # Errors
    /// Returns request failures; reconcile unknown outcomes before retrying.
    pub async fn resume_card_guard(
        &self,
        card: &str,
        key: Option<&str>,
    ) -> Result<(), ClientError> {
        let request = self.request(
            reqwest::Method::POST,
            &format!("/cards/{}/loop-guard/resume", card_segment(card)?),
        );
        empty(idempotency(request, key), Surface::General).await
    }

    /// Reset the Channel's Loop Guard streak using human authority.
    /// # Errors
    /// Returns request failures; reconcile unknown outcomes before retrying.
    pub async fn resume_channel_guard(
        &self,
        channel: Uuid,
        key: Option<&str>,
    ) -> Result<(), ClientError> {
        let request = self.request(
            reqwest::Method::POST,
            &format!("/channels/{channel}/loop-guard/resume"),
        );
        empty(idempotency(request, key), Surface::General).await
    }

    endpoint!(
        retry_channel_delivery(
            channel: Uuid,
            delivery: Uuid,
            key: &str,
        ) -> dto::RetryChannelDeliveryReceipt,
        General,
        json,
        POST,
        format!("/channels/{channel}/deliveries/{delivery}/retry"),
        header("Idempotency-Key", key)
    );
}

impl WorkspaceClient<AgentCredential> {
    endpoint!(
        agent_notify(key: &str, request: &NotifyRequest) -> NotifyResponse,
        General,
        json,
        POST,
        "/notify",
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        claim_delivery(delivery: Uuid, request: &dto::ClaimDelivery) -> dto::DeliveryClaim,
        General,
        json,
        POST,
        format!("/deliveries/{delivery}/claim"),
        json(request)
    );
    /// Read the input of the exact delivery fenced by the Agent's active claim.
    /// # Errors
    /// Returns a transport or protocol error unless Core responds with `200 OK` and valid input.
    pub async fn delivery_input(
        &self,
        delivery: Uuid,
        query: &DeliveryInputQuery,
    ) -> Result<dto::DeliveryInput, ClientError> {
        let request = self
            .request(Method::GET, &format!("/deliveries/{delivery}/input"))
            .query(query);
        let received = send(request, Surface::General).await?;
        // Callers use this read as evidence of fenced native input adoption.
        if received.0.status() != StatusCode::OK {
            return Err(ClientError::Protocol);
        }
        decode_json(received).await
    }
    endpoint!(
        reconcile_delivery(
            delivery: Uuid,
            request: &dto::ReconcileDelivery,
        ) -> dto::DeliveryReconciliation,
        General,
        json,
        POST,
        format!("/deliveries/{delivery}/reconcile"),
        json(request)
    );
    endpoint!(
        renew_delivery(delivery: Uuid, request: &dto::RenewDelivery) -> dto::DeliveryLease,
        General,
        json,
        POST,
        format!("/deliveries/{delivery}/renew"),
        json(request)
    );
    endpoint!(
        complete_delivery(
            delivery: Uuid,
            request: &dto::CompleteDelivery,
        ) -> dto::DeliveryCompletion,
        General,
        json,
        POST,
        format!("/deliveries/{delivery}/complete"),
        json(request)
    );
    endpoint!(
        report_delivery(delivery: Uuid, request: &dto::DeliveryReportRequest) -> (),
        General,
        empty,
        POST,
        format!("/deliveries/{delivery}/report"),
        json(request)
    );

    /// Settle a failed delivery using the normal terminal operation and its fence.
    /// # Errors
    /// Returns the completion failure; reconcile uncertain writes before retrying.
    pub async fn fail_delivery(
        &self,
        delivery: Uuid,
        fence: dto::DeliveryClaimFence,
        terminal_operation_id: Uuid,
    ) -> Result<dto::DeliveryCompletion, ClientError> {
        self.complete_delivery(
            delivery,
            &dto::CompleteDelivery {
                fence,
                terminal_operation_id,
                outcome: dto::DeliveryOutcome::Failed,
                failure_reason: None,
            },
        )
        .await
    }
}

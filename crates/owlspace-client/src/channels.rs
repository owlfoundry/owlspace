use owlspace_types::{
    channels as dto,
    discussion::Attachment,
    discussion::DetailQuery,
    kanban::{CardMutation, CreateCard},
};
use reqwest::Method;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    ClientError, ScopedPat, WorkspaceClient,
    error::Surface,
    transport::{endpoint, idempotency, json},
};

#[derive(Clone, Debug, Default, Serialize)]
pub struct ChannelHistoryQuery {
    pub after_seq: Option<i64>,
    pub before_seq: Option<i64>,
    pub limit: Option<i64>,
}

impl<C> WorkspaceClient<C> {
    endpoint!(list_channels() -> Vec<dto::ChannelSummary>, General, json, GET, "/channels");
    endpoint!(
        get_channel(channel: Uuid) -> dto::ChannelSnapshot,
        General,
        json,
        GET,
        format!("/channels/{channel}")
    );
    endpoint!(
        get_channel_message(channel: Uuid, message: Uuid, query: &DetailQuery) -> dto::Message,
        General,
        json,
        GET,
        format!("/channels/{channel}/messages/{message}"),
        query(query)
    );
    endpoint!(
        channel_history(channel: Uuid, page: &ChannelHistoryQuery) -> dto::ChannelHistory,
        General,
        json,
        GET,
        format!("/channels/{channel}/messages"),
        query(page)
    );
    endpoint!(
        delete_channel_message(channel: Uuid, message: Uuid, expected_revision: i64) -> (),
        General,
        empty,
        DELETE,
        format!("/channels/{channel}/messages/{message}"),
        query(&[("expected_revision", expected_revision)])
    );
    endpoint!(
        list_message_attachments(channel: Uuid, message: Uuid) -> Vec<Attachment>,
        General,
        json,
        GET,
        format!("/channels/{channel}/messages/{message}/attachments")
    );

    /// Send a Channel message, optionally with the caller's idempotency key.
    /// # Errors
    /// Returns the request failure; reconcile unknown outcomes before retrying.
    pub async fn send_channel_message(
        &self,
        channel: Uuid,
        key: Option<&str>,
        body: &dto::CreateMessage,
    ) -> Result<dto::MessageMutation, ClientError> {
        let request = self
            .request(Method::POST, &format!("/channels/{channel}/messages"))
            .json(body);
        json(idempotency(request, key), Surface::General).await
    }

    /// Edit a Channel message with its source revision and optional idempotency key.
    /// # Errors
    /// Returns the request failure; reconcile unknown outcomes before retrying.
    pub async fn edit_channel_message(
        &self,
        channel: Uuid,
        message: Uuid,
        key: Option<&str>,
        body: &dto::EditMessage,
    ) -> Result<dto::MessageMutation, ClientError> {
        let request = self
            .request(
                Method::PATCH,
                &format!("/channels/{channel}/messages/{message}"),
            )
            .json(body);
        json(idempotency(request, key), Surface::General).await
    }

    /// Create a Card linked to its source Channel message, using the Kanban create operation.
    /// # Errors
    /// Rejects requests without both source identifiers and propagates request failures.
    pub async fn create_card_from_message(
        &self,
        board: Uuid,
        body: &CreateCard,
    ) -> Result<CardMutation, ClientError> {
        if body.source_channel_id.is_none() || body.source_message_id.is_none() {
            return Err(ClientError::Validation(reqwest::StatusCode::BAD_REQUEST));
        }
        self.create_card(board, body).await
    }
}

impl WorkspaceClient<crate::AgentCredential> {
    /// Send to a member without pre-opening a DM. The canonical pair owns the operation key.
    /// # Errors
    /// Returns an authorization, thread reset, or request error.
    pub async fn send_dm_to_member(
        &self,
        account: Uuid,
        key: &str,
        body: &dto::SendDmToMember,
    ) -> Result<dto::MessageMutation, ClientError> {
        let request = self
            .request(
                Method::POST,
                &format!("/agent-dms/by-account/{account}/messages"),
            )
            .json(body);
        json(idempotency(request, Some(key)), Surface::General).await
    }
}

impl WorkspaceClient<ScopedPat> {
    endpoint!(
        create_channel(request: &dto::CreateChannel) -> dto::Channel,
        General,
        json,
        POST,
        "/channels",
        json(request)
    );
    endpoint!(
        update_channel(channel: Uuid, request: &dto::UpdateChannel) -> dto::Channel,
        Kanban,
        json,
        PATCH,
        format!("/channels/{channel}"),
        json(request)
    );
    endpoint!(
        set_channel_member(
            channel: Uuid,
            kind: dto::ChannelMemberKind,
            id: Uuid,
            request: &dto::SetChannelMember,
        ) -> (),
        General,
        empty,
        PUT,
        format!("/channels/{channel}/members/{}/{id}", member_kind(kind)),
        json(request)
    );
    endpoint!(
        remove_channel_member(channel: Uuid, kind: dto::ChannelMemberKind, id: Uuid) -> (),
        General,
        empty,
        DELETE,
        format!("/channels/{channel}/members/{}/{id}", member_kind(kind))
    );
    endpoint!(
        mark_channel_read(
            channel: Uuid,
            request: &dto::ChannelReadCursor,
        ) -> dto::ChannelReadCursor,
        General,
        json,
        PUT,
        format!("/channels/{channel}/read-cursor"),
        json(request)
    );
    endpoint!(
        open_agent_dm(agent: Uuid) -> dto::Channel,
        General,
        json,
        PUT,
        format!("/agent-dms/{agent}")
    );
    endpoint!(
        open_human_dm(account: Uuid) -> dto::ChannelSnapshot,
        General,
        json,
        PUT,
        format!("/human-dms/{account}")
    );

    endpoint!(
        reset_channel_thread(
            channel: Uuid,
            body: &dto::ExpectedThreadEpoch,
        ) -> dto::MessageMutation,
        General,
        json,
        POST,
        format!("/channels/{channel}/reset-thread"),
        json(body)
    );
}

const fn member_kind(kind: dto::ChannelMemberKind) -> &'static str {
    match kind {
        dto::ChannelMemberKind::Human => "human",
        dto::ChannelMemberKind::Agent => "agent",
    }
}

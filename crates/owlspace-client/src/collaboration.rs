use owlspace_types::{
    InboxNoticesResponse, InboxResponse, NotificationCategory, NotificationIdsRequest,
    fleet::{WorkspaceProject, WorkspaceProjectName, WorkspaceProjects},
    identity::{DirectoryAgents, DirectoryMembers, WhoAmI},
    kanban::{AttachmentOwnerKind, AttachmentPage, CardFollow},
};
use reqwest::{Method, header::AUTHORIZATION};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AgentCredential, ClientError, OwlSpaceClient, ScopedPat, WorkspaceClient,
    error::Surface,
    kanban::card_segment,
    transport::{endpoint, json},
};

/// A continuation of the selected principal's Workspace identity page.
#[derive(Clone, Debug, Default, Serialize)]
pub struct IdentityQuery<'a> {
    pub cursor: Option<&'a str>,
    pub limit: Option<u16>,
}

/// Directory pagination and name filtering.
#[derive(Clone, Debug, Default, Serialize)]
pub struct DirectoryQuery<'a> {
    pub query: Option<&'a str>,
    pub cursor: Option<Uuid>,
    pub limit: Option<u16>,
}

/// Inbox group pagination and filtering.
#[derive(Clone, Debug, Default, Serialize)]
pub struct InboxQuery<'a> {
    pub cursor: Option<&'a str>,
    pub limit: Option<u16>,
    pub done: bool,
    pub category: Option<NotificationCategory>,
}

/// Workspace attachment filters.
#[derive(Clone, Debug, Default, Serialize)]
pub struct AttachmentQuery<'a> {
    pub cursor: Option<&'a str>,
    pub limit: Option<u16>,
    pub owner_kind: Option<AttachmentOwnerKind>,
}

impl OwlSpaceClient {
    /// Inspect a Human's Scoped PAT authority without selecting a Workspace.
    /// # Errors
    /// Returns an authentication, transport, or protocol failure.
    pub async fn whoami_pat(
        &self,
        credential: &ScopedPat,
        query: &IdentityQuery<'_>,
    ) -> Result<WhoAmI, ClientError> {
        json(
            self.request(Method::GET, "/api/machine/whoami")
                .header(AUTHORIZATION, credential.header.clone())
                .query(query),
            Surface::General,
        )
        .await
    }

    /// Inspect the Agent Credential's live identity without selecting a Workspace.
    /// # Errors
    /// Returns an authentication, transport, or protocol failure.
    pub async fn whoami_agent(&self, credential: &AgentCredential) -> Result<WhoAmI, ClientError> {
        json(
            self.request(Method::GET, "/api/machine/whoami")
                .header(AUTHORIZATION, credential.0.clone()),
            Surface::General,
        )
        .await
    }
}

impl<C> WorkspaceClient<C> {
    /// Inspect the same principal used by Workspace operations.
    /// # Errors
    /// Returns an authentication, transport, or protocol failure.
    pub async fn whoami(&self, query: &IdentityQuery<'_>) -> Result<WhoAmI, ClientError> {
        json(
            self.authorize(self.base.request(Method::GET, "/api/machine/whoami"))
                .query(query),
            Surface::General,
        )
        .await
    }

    endpoint!(
        directory_members(query: &DirectoryQuery<'_>) -> DirectoryMembers,
        General,
        json,
        GET,
        "/directory/members",
        query(query)
    );
    endpoint!(
        directory_agents(query: &DirectoryQuery<'_>, dispatchable_only: bool) -> DirectoryAgents,
        General,
        json,
        GET,
        "/directory/agents",
        query(query),
        query(&[("dispatchable_only", dispatchable_only)])
    );
    endpoint!(list_projects() -> WorkspaceProjects, General, json, GET, "/projects");
    endpoint!(
        create_project(request: &WorkspaceProjectName) -> WorkspaceProject,
        General,
        json,
        POST,
        "/projects",
        json(request)
    );
    endpoint!(
        list_attachments(query: &AttachmentQuery<'_>) -> AttachmentPage,
        Kanban,
        json,
        GET,
        "/attachments",
        query(query)
    );
}

impl WorkspaceClient<ScopedPat> {
    endpoint!(
        list_inbox(query: &InboxQuery<'_>) -> InboxResponse,
        General,
        json,
        GET,
        "/inbox",
        query(query)
    );
    endpoint!(
        list_inbox_notices(
            anchor_kind: &str,
            anchor_id: Uuid,
            query: &InboxQuery<'_>,
        ) -> InboxNoticesResponse,
        General,
        json,
        GET,
        "/inbox/notices",
        query(query),
        query(&[
            ("anchor_kind", anchor_kind),
            ("anchor_id", &anchor_id.to_string())
        ])
    );
    endpoint!(
        mark_inbox_read(request: &NotificationIdsRequest) -> (),
        General,
        empty,
        POST,
        "/inbox/read",
        json(request)
    );
    endpoint!(
        mark_inbox_done(request: &NotificationIdsRequest) -> (),
        General,
        empty,
        POST,
        "/inbox/done",
        json(request)
    );
    endpoint!(
        reopen_inbox(request: &NotificationIdsRequest) -> (),
        General,
        empty,
        POST,
        "/inbox/reopen",
        json(request)
    );
    endpoint!(
        get_card_follow(card: &str) -> CardFollow,
        Kanban,
        json,
        GET,
        format!("/cards/{}/follow", card_segment(card)?)
    );
    endpoint!(
        set_card_follow(card: &str, request: &CardFollow) -> CardFollow,
        Kanban,
        json,
        PUT,
        format!("/cards/{}/follow", card_segment(card)?),
        json(request)
    );
}

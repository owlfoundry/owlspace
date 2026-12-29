use crate::{
    InboxNoticesResponse, InboxResponse, NotificationCategory, NotificationIdsRequest,
    auth::AuthFailure,
    fleet::{WorkspaceProject, WorkspaceProjectName, WorkspaceProjects},
    identity::{DirectoryAgents, DirectoryMembers, WhoAmI},
};

#[utoipa::path(get, path = "/api/machine/whoami", tag = "Identity",
    params(("cursor" = Option<String>, Query), ("limit" = Option<u16>, Query)),
    security(("scoped_pat" = []), ("agent_bearer" = [])),
    responses((status = 200, body = WhoAmI), (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn whoami() {}

#[utoipa::path(get, path = "/api/machine/organizations/{org}/workspaces/{workspace}/directory/members", tag = "Directory",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("query" = Option<String>, Query), ("cursor" = Option<Uuid>, Query), ("limit" = Option<u16>, Query)),
    security(("scoped_pat" = []), ("agent_bearer" = [])),
    responses((status = 200, body = DirectoryMembers), (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn members() {}

#[utoipa::path(get, path = "/api/machine/organizations/{org}/workspaces/{workspace}/directory/agents", tag = "Directory",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("query" = Option<String>, Query), ("cursor" = Option<Uuid>, Query), ("limit" = Option<u16>, Query), ("dispatchable_only" = Option<bool>, Query)),
    security(("scoped_pat" = []), ("agent_bearer" = [])),
    responses((status = 200, body = DirectoryAgents), (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn agents() {}

#[utoipa::path(get, path = "/api/machine/organizations/{org}/workspaces/{workspace}/projects", tag = "Projects",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("scoped_pat" = []), ("agent_bearer" = [])),
    responses((status = 200, body = WorkspaceProjects), (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn list_projects() {}

#[utoipa::path(post, path = "/api/machine/organizations/{org}/workspaces/{workspace}/projects", tag = "Projects",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("scoped_pat" = []), ("agent_bearer" = [])), request_body = WorkspaceProjectName,
    responses((status = 201, body = WorkspaceProject), (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn create_project() {}

#[utoipa::path(
        get,
        path = "/api/machine/organizations/{org}/workspaces/{workspace}/inbox",
        tag = "Inbox",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("cursor" = Option<String>, Query), ("done" = Option<bool>, Query), ("category" = Option<NotificationCategory>, Query), ("limit" = Option<u32>, Query)),
        security(("scoped_pat" = [])),
        responses((status = 200, body = InboxResponse), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
#[allow(dead_code)]
pub(crate) fn inbox() {}

#[utoipa::path(
        get,
        path = "/api/machine/organizations/{org}/workspaces/{workspace}/inbox/notices",
        tag = "Inbox",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("anchor_kind" = String, Query), ("anchor_id" = Uuid, Query), ("cursor" = Option<String>, Query), ("done" = Option<bool>, Query), ("category" = Option<NotificationCategory>, Query), ("limit" = Option<u32>, Query), ("unread_only" = Option<bool>, Query)),
        security(("scoped_pat" = [])),
        responses((status = 200, body = InboxNoticesResponse), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
#[allow(dead_code)]
pub(crate) fn inbox_notices() {}

#[utoipa::path(
        post,
        path = "/api/machine/organizations/{org}/workspaces/{workspace}/inbox/read",
        tag = "Inbox",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
        security(("scoped_pat" = [])),
        request_body = NotificationIdsRequest,
        responses((status = 204), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
#[allow(dead_code)]
pub(crate) fn inbox_read() {}

#[utoipa::path(
        post,
        path = "/api/machine/organizations/{org}/workspaces/{workspace}/inbox/done",
        tag = "Inbox",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
        security(("scoped_pat" = [])),
        request_body = NotificationIdsRequest,
        responses((status = 204), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
#[allow(dead_code)]
pub(crate) fn inbox_done() {}

#[utoipa::path(
        post,
        path = "/api/machine/organizations/{org}/workspaces/{workspace}/inbox/reopen",
        tag = "Inbox",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
        security(("scoped_pat" = [])),
        request_body = NotificationIdsRequest,
        responses((status = 204), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
#[allow(dead_code)]
pub(crate) fn inbox_reopen() {}

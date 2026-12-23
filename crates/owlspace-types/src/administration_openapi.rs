use crate::{
    administration::{
        CreateOrganizationRequest, CreatedGroup, CreatedInvite, CreatedOrganization,
        CreatedWorkspace, InviteCreate, InvitePreview, InviteSummary, OrgMembership,
        OrgMembershipUpdate, ProfileUpdate, ResourceName, WorkspaceCreate, WorkspaceGroup,
        WorkspaceMembership, WorkspaceMembershipUpdate, WorkspaceUpdate,
    },
    auth::AuthFailure,
    auth_openapi::{endpoint, json_endpoint},
};

endpoint!(update_profile, patch "/api/browser/me", 204 "Display name updated",
    request_body (content = ProfileUpdate), security(("browser_session" = [], "origin" = [], "csrf" = [])));

json_endpoint!(create_organization, post "/api/browser/organizations", 201 "Team Organization created (multi-Organization only)" => CreatedOrganization,
    request_body (content = CreateOrganizationRequest), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(rename_organization, patch "/api/browser/organizations/{org}", 204 "Organization renamed",
    params(("org" = Uuid, Path)), request_body (content = ResourceName), security(("browser_session" = [], "origin" = [], "csrf" = [])));

json_endpoint!(list_organization_members, get "/api/browser/organizations/{org}/members", 200 "Active Organization memberships" => Vec<OrgMembership>,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));

endpoint!(set_organization_member, put "/api/browser/organizations/{org}/members/{account}", 204 "Organization membership set; owner changes require the Owner role",
    params(("org" = Uuid, Path), ("account" = Uuid, Path)), request_body (content = OrgMembershipUpdate), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(remove_organization_member, delete "/api/browser/organizations/{org}/members/{account}", 204 "Organization membership removed; owner changes require the Owner role",
    params(("org" = Uuid, Path), ("account" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

json_endpoint!(create_workspace, post "/api/browser/organizations/{org}/workspaces", 201 "Workspace and default Channel created" => CreatedWorkspace,
    params(("org" = Uuid, Path)), request_body (content = WorkspaceCreate), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(update_workspace, patch "/api/browser/organizations/{org}/workspaces/{workspace}", 204 "Workspace name and baseline access updated atomically",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), request_body (content = WorkspaceUpdate), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(archive_workspace, post "/api/browser/organizations/{org}/workspaces/{workspace}/archive", 204 "Additional Workspace archived",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(reopen_workspace, post "/api/browser/organizations/{org}/workspaces/{workspace}/reopen", 204 "Archived Workspace reopened",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(delete_workspace, delete "/api/browser/organizations/{org}/workspaces/{workspace}", 204 "Additional Workspace deleted",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

json_endpoint!(list_workspace_memberships, get "/api/browser/organizations/{org}/workspaces/{workspace}/memberships", 200 "Explicit Workspace memberships" => Vec<WorkspaceMembership>,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [])));

endpoint!(set_workspace_membership, put "/api/browser/organizations/{org}/workspaces/{workspace}/memberships/{account}", 204 "Explicit Workspace role set",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("account" = Uuid, Path)), request_body (content = WorkspaceMembershipUpdate), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(remove_workspace_membership, delete "/api/browser/organizations/{org}/workspaces/{workspace}/memberships/{account}", 204 "Explicit Workspace membership removed",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("account" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

json_endpoint!(list_workspace_groups, get "/api/browser/organizations/{org}/workspaces/{workspace}/groups", 200 "Groups, explicit principals, and Machine grants" => Vec<WorkspaceGroup>,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [])));

json_endpoint!(create_workspace_group, post "/api/browser/organizations/{org}/workspaces/{workspace}/groups", 201 "Workspace Group created" => CreatedGroup,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), request_body (content = ResourceName), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(rename_workspace_group, patch "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}", 204 "Workspace Group renamed",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("group" = Uuid, Path)), request_body (content = ResourceName), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(delete_workspace_group, delete "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}", 204 "Workspace Group and its assignments removed",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("group" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(add_group_principal, put "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/principals/{principal}", 204 "Principal granted Group membership",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("group" = Uuid, Path), ("principal" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

endpoint!(remove_group_principal, delete "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/principals/{principal}", 204 "Principal removed from Group",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("group" = Uuid, Path), ("principal" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

json_endpoint!(list_organization_invites, get "/api/browser/organizations/{org}/invites", 200 "Active invites without secrets" => Vec<InviteSummary>,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));

endpoint!(revoke_organization_invite, delete "/api/browser/organizations/{org}/invites/{invite}", 204 "Invite revoked at the selected scope",
    params(("org" = Uuid, Path), ("invite" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

#[utoipa::path(post, path = "/api/browser/organizations/{org}/invites", operation_id = "mint_organization_invite",
    params(("org" = Uuid, Path), ("Idempotency-Key" = Option<String>, Header)), request_body (content = InviteCreate), security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 201, description = "Invite minted; token revealed once", body = CreatedInvite, headers(("Cache-Control" = String, description = "no-store"))),
        (status = 200, description = "Idempotent replay without a token", body = CreatedInvite, headers(("Cache-Control" = String, description = "no-store"))),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn mint_organization_invite() {}

json_endpoint!(list_workspace_invites, get "/api/browser/organizations/{org}/workspaces/{workspace}/invites", 200 "Active invites without secrets" => Vec<InviteSummary>,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [])));

endpoint!(revoke_workspace_invite, delete "/api/browser/organizations/{org}/workspaces/{workspace}/invites/{invite}", 204 "Invite revoked at the selected scope",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("invite" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

#[utoipa::path(post, path = "/api/browser/organizations/{org}/workspaces/{workspace}/invites", operation_id = "mint_workspace_invite",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("Idempotency-Key" = Option<String>, Header)), request_body (content = InviteCreate), security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 201, description = "Invite minted; token revealed once", body = CreatedInvite, headers(("Cache-Control" = String, description = "no-store"))),
        (status = 200, description = "Idempotent replay without a token", body = CreatedInvite, headers(("Cache-Control" = String, description = "no-store"))),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn mint_workspace_invite() {}

#[utoipa::path(get, path = "/api/browser/invites/{token}", operation_id = "preview_invite",
    params(("token" = String, Path)),
    responses((status = 200, description = "Invite preview; does not redeem the token", body = InvitePreview, headers(("Cache-Control" = String, description = "no-store"))),
        (status = 404, description = "Invite unavailable", body = AuthFailure),
        (status = 429, description = "Preview rate limit reached", body = AuthFailure),
        (status = "default", description = "Invite preview failed", body = AuthFailure)))]
#[allow(dead_code)]
fn preview_invite() {}

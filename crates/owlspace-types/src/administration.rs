//! Browser account, tenant, and access administration DTOs.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

macro_rules! wire_enum {
    ($name:ident { $($variant:ident),+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    };
}

wire_enum!(OrganizationKind { Fixed, Team });
wire_enum!(OrgRole {
    Viewer,
    Member,
    Admin,
    Owner
});
wire_enum!(WorkspaceRole {
    Viewer,
    Member,
    Admin
});
wire_enum!(DefaultAccess { None, Read, Write });
wire_enum!(WorkspaceStatus {
    Active,
    Archived,
    Deleted
});
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AuthProvider {
    LocalPassword,
    #[serde(rename = "owlauth")]
    OwlAuth,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SessionContext {
    #[schema(required = true)]
    pub avatar_url: Option<String>,
    pub account_id: Uuid,
    pub csrf_token: String,
    pub must_change_password: bool,
    /// Foreground activity can renew this BFF session without signing in again.
    #[serde(default)]
    pub idle_renewal_available: bool,
    #[schema(required = true)]
    pub email: Option<String>,
    pub display_name: String,
    pub organizations: Vec<SessionOrganization>,
    /// Browser discovery for this session as returned by `GET /api/browser/capabilities`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<crate::CapabilitiesResponse>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SessionOrganization {
    pub organization_id: Uuid,
    pub name: String,
    pub kind: OrganizationKind,
    pub role: OrgRole,
    pub suspended: bool,
    pub workspaces: Vec<SessionWorkspace>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SessionWorkspace {
    pub workspace_id: Uuid,
    pub name: String,
    pub effective_role: WorkspaceRole,
    pub default_access: DefaultAccess,
    pub lifecycle: WorkspaceStatus,
    pub is_default: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ProfileUpdate {
    pub display_name: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ResourceName {
    pub name: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CreateOrganizationRequest {
    pub name: String,
    /// Defaults to the Organization name when omitted or blank.
    pub workspace_name: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CreatedOrganization {
    pub organization_id: Uuid,
    pub default_workspace_id: Uuid,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceCreate {
    pub name: String,
    pub default_access: Option<DefaultAccess>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceUpdate {
    pub name: Option<String>,
    pub default_access: Option<DefaultAccess>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CreatedWorkspace {
    pub workspace_id: Uuid,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OrgMembership {
    #[schema(required = true)]
    pub avatar_url: Option<String>,
    pub account_id: Uuid,
    pub display_name: String,
    pub role: OrgRole,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OrgMembershipUpdate {
    pub role: OrgRole,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceMembership {
    #[schema(required = true)]
    pub avatar_url: Option<String>,
    pub account_id: Uuid,
    pub principal_id: Uuid,
    pub display_name: String,
    pub role: WorkspaceRole,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceMembershipUpdate {
    pub role: WorkspaceRole,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceGroup {
    pub group_id: Uuid,
    pub name: String,
    pub principal_ids: Vec<Uuid>,
    pub machine_grants: Vec<GroupMachineGrant>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct GroupMachineGrant {
    pub machine_id: Uuid,
    pub automatic: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CreatedGroup {
    pub group_id: Uuid,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct InviteCreate {
    pub role: WorkspaceRole,
    pub max_uses: Option<i32>,
    #[serde(with = "time::serde::rfc3339::option", default)]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub expires_at: Option<OffsetDateTime>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct InviteSummary {
    pub invite_id: Uuid,
    pub role: WorkspaceRole,
    pub max_uses: Option<i32>,
    pub uses_count: i32,
    #[serde(with = "time::serde::rfc3339::option", default)]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub expires_at: Option<OffsetDateTime>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CreatedInvite {
    pub invite_id: Uuid,
    /// Shown only on the original successful mint; an idempotent retry returns no token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct InvitePreview {
    pub organization_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_name: Option<String>,
    pub role: WorkspaceRole,
    pub auth_providers: Vec<AuthProvider>,
}

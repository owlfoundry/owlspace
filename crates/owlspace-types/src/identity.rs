//! Identity and collaboration directory projections for delegated clients.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    HumanPresence,
    administration::{OrgRole, WorkspaceRole, WorkspaceStatus},
    auth::PatScope,
    fleet::{AgentPermission, AgentPresence, DeliveryPurpose, MachineKind},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HumanCredentialKind {
    Pat,
    Oauth,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
pub struct EffectiveCapabilities {
    pub read: bool,
    pub write: bool,
    pub automation_write: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct OrganizationIdentity {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct HumanOrganizationIdentity {
    pub id: Uuid,
    pub name: String,
    pub role: OrgRole,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceIdentity {
    pub id: Uuid,
    pub name: String,
    pub status: WorkspaceStatus,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct GrantedWorkspace {
    pub workspace_id: Uuid,
    pub name: String,
    pub status: WorkspaceStatus,
    pub principal_id: Option<Uuid>,
    pub workspace_role: Option<WorkspaceRole>,
    pub granted_scope: PatScope,
    pub effective_capabilities: EffectiveCapabilities,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct HumanIdentity {
    pub account_id: Uuid,
    pub display_name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct OwnerIdentity {
    pub account_id: Uuid,
    pub principal_id: Option<Uuid>,
    pub display_name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MachineIdentity {
    pub machine_id: Uuid,
    pub name: String,
    pub kind: MachineKind,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AgentIdentity {
    pub agent_id: Uuid,
    pub principal_id: Uuid,
    pub name: String,
    pub permissions: Vec<AgentPermission>,
    pub delivery_purposes: Vec<DeliveryPurpose>,
    pub is_default_agent: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "actor_kind", rename_all = "snake_case")]
pub enum WhoAmI {
    Agent {
        organization: OrganizationIdentity,
        workspace: WorkspaceIdentity,
        agent: Box<AgentIdentity>,
        owner: OwnerIdentity,
        machine: MachineIdentity,
        effective_capabilities: EffectiveCapabilities,
    },
    Human {
        credential_kind: HumanCredentialKind,
        human: HumanIdentity,
        organization: HumanOrganizationIdentity,
        workspaces: Vec<GrantedWorkspace>,
        next_cursor: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DirectoryMember {
    pub account_id: Uuid,
    pub principal_id: Option<Uuid>,
    pub display_name: String,
    pub presence: HumanPresence,
    pub is_self: bool,
    pub is_my_owner: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent collaboration facts in the wire contract"
)]
pub struct DirectoryAgent {
    pub agent_id: Uuid,
    pub principal_id: Uuid,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<HumanIdentity>,
    pub machine: MachineIdentity,
    pub is_default_agent: bool,
    pub is_self: bool,
    pub presence: AgentPresence,
    pub credential_active: bool,
    pub delivery_purposes: Vec<DeliveryPurpose>,
    pub can_dispatch: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DirectoryMembers {
    pub items: Vec<DirectoryMember>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DirectoryAgents {
    pub items: Vec<DirectoryAgent>,
    pub next_cursor: Option<Uuid>,
}

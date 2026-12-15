import type { Schema } from "./session";

export type OrgAuthority = Pick<
  Schema<"SessionOrganization">,
  "role" | "suspended"
>;
export type WorkspaceAuthority = Pick<
  Schema<"SessionWorkspace">,
  "effective_role" | "lifecycle"
>;

export function workspaceCapabilities(
  org: OrgAuthority,
  workspace: WorkspaceAuthority,
) {
  const organizationAdmin = org.role === "owner" || org.role === "admin";
  const workspaceAdmin = workspace.effective_role === "admin";
  const workspaceMember = workspace.effective_role !== "viewer";
  const organizationMember = org.role !== "viewer";
  const readOnly = org.suspended || workspace.lifecycle !== "active";
  return {
    organizationAdmin,
    organizationMember,
    organizationWrite: organizationAdmin && !org.suspended,
    organizationOwner: org.role === "owner",
    workspaceAdmin,
    workspaceMember,
    workspaceWrite: workspaceMember && !readOnly,
    workspaceManage: workspaceAdmin && !readOnly,
    machineEnroll: organizationMember && !org.suspended,
    machinesManage: workspaceAdmin && !org.suspended,
    webhooks: workspaceAdmin || organizationAdmin,
    readOnly,
  };
}

export type WorkspaceCapabilities = ReturnType<typeof workspaceCapabilities>;

export function connectorCapabilities(
  org: OrgAuthority,
  workspace: WorkspaceAuthority,
) {
  const access = workspaceCapabilities(org, workspace);
  return {
    personal: access.organizationMember && !org.suspended,
    workspace: access.organizationMember && access.workspaceWrite,
    organization: access.organizationWrite,
  };
}

export function cloudAgentCapabilities(
  org: OrgAuthority,
  workspace: WorkspaceAuthority,
  machineOwner: boolean,
) {
  const access = workspaceCapabilities(org, workspace);
  const canCleanup =
    workspace.lifecycle !== "deleted" &&
    access.organizationMember &&
    (access.workspaceMember || access.organizationAdmin) &&
    (machineOwner || access.organizationAdmin);
  return {
    canWrite:
      machineOwner && access.workspaceWrite && access.organizationMember,
    canCleanup,
    // Unbind is owned by the registered Agent owner; a different Org admin can only revoke.
    canUnbind: canCleanup && machineOwner,
  };
}

export const canReadCloudBinding = (
  hasConnection: boolean,
  ownsMachine: boolean,
) => hasConnection || ownsMachine;

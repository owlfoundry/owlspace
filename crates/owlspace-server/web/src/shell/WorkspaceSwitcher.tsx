import type { Schema } from "../api/session";
import { Combobox, Icon, WorkspaceMark } from "../components/ui";
import type { WorkspaceProps } from "../pages/Workspace";
import { defaultWorkspace, workspacePath } from "../routes";

const createWorkspace = "create-workspace";

export function WorkspaceSwitcher({
  org,
  workspace,
  tenancy,
  organizations,
  allowCreate,
  create,
  open,
}: WorkspaceProps & {
  organizations: Schema<"SessionContext">["organizations"];
  allowCreate: boolean;
  create: () => void;
  open: (_path: string) => void;
}) {
  return (
    <div className="workspace-switchers">
      <Combobox
        aria-label="Switch Workspace"
        className="workspace-switcher"
        value={workspace.workspace_id}
        onValueChange={(id) => {
          if (id === createWorkspace) {
            create();
            return;
          }
          const next = org.workspaces.find((item) => item.workspace_id === id);
          if (next) open(workspacePath(tenancy, org, next));
        }}
        options={[
          ...org.workspaces.map((item) => ({
            value: item.workspace_id,
            label: item.name,
            icon: <WorkspaceMark name={item.name} />,
            description:
              item.lifecycle !== "active" ? "Archived · Read only" : undefined,
          })),
          ...(allowCreate
            ? [
                {
                  value: createWorkspace,
                  label: "Create Workspace",
                  group: "Actions",
                  icon: <Icon name="plus" />,
                },
              ]
            : []),
        ]}
      />
      {tenancy === "multi_organization" && (
        <Combobox
          aria-label="Switch Organization"
          className="organization-switcher"
          value={org.organization_id}
          onValueChange={(id) => {
            const next = defaultWorkspace(
              organizations.filter(
                (candidate) => candidate.organization_id === id,
              ),
            );
            open(
              next
                ? workspacePath(tenancy, next.org, next.workspace)
                : `/organization/${id}`,
            );
          }}
          options={organizations.map((candidate) => ({
            value: candidate.organization_id,
            label: candidate.name,
          }))}
        />
      )}
    </div>
  );
}

import { useLocale } from "../i18n/provider";
import type { Schema } from "../api/session";
import { Combobox, Icon, WorkspaceMark } from "../components/ui";
import type { WorkspaceProps } from "../pages/Workspace";
import {
  defaultWorkspace,
  inboxWorkspace,
  workspacePath,
  type Org,
  type Workspace,
} from "../routes";
import type {
  ResolvedOrganizationBadge,
  SurfaceLink,
} from "./extension-surfaces";
import {
  OrganizationBadgeStrip,
  OrganizationOptionLabel,
} from "./SurfaceActions";

const createWorkspace = "create-workspace";
const createOrganization = "create-organization";

export function OrganizationPicker({
  org,
  organizations,
  badges,
  prominent = false,
  onSwitch,
  onCreate,
}: {
  org: Org;
  organizations: readonly Org[];
  badges?: ReadonlyMap<string, ResolvedOrganizationBadge> | undefined;
  prominent?: boolean;
  onSwitch: (_id: string) => void;
  onCreate: () => void;
}) {
  const { t } = useLocale();
  return (
    <Combobox
      aria-label={t("nav.switchOrganization")}
      className={prominent ? "workspace-switcher" : "organization-switcher"}
      value={org.organization_id}
      onValueChange={(id) =>
        id === createOrganization ? onCreate() : onSwitch(id)
      }
      options={[
        ...organizations.map((candidate) => ({
          value: candidate.organization_id,
          label: candidate.name,
          presentation: (
            <OrganizationOptionLabel
              name={candidate.name}
              badge={badges?.get(candidate.organization_id)}
            />
          ),
        })),
        {
          value: createOrganization,
          label: t("workspace.createOrganization"),
          icon: <Icon name="plus" />,
        },
      ]}
    />
  );
}

export function WorkspacePicker({
  org,
  workspace,
  onSwitch,
  onCreate,
}: {
  org: Org;
  workspace: Workspace;
  onSwitch: (_workspace: Workspace) => void;
  onCreate?: (() => void) | undefined;
}) {
  const { t } = useLocale();
  const workspaces = org.workspaces.filter(
    ({ lifecycle }) => lifecycle !== "deleted",
  );
  return (
    <Combobox
      aria-label={t("nav.switchWorkspace")}
      className="workspace-switcher"
      value={workspace.workspace_id}
      onValueChange={(id) => {
        if (id === createWorkspace) {
          onCreate?.();
          return;
        }
        const next = workspaces.find(({ workspace_id }) => workspace_id === id);
        if (next && id !== workspace.workspace_id) onSwitch(next);
      }}
      options={[
        ...workspaces.map((item) => ({
          value: item.workspace_id,
          label: item.name,
          icon: <WorkspaceMark name={item.name} />,
          description:
            item.lifecycle !== "active"
              ? t("workspace.archivedReadOnly")
              : undefined,
        })),
        ...(onCreate
          ? [
              {
                value: createWorkspace,
                label: t("workspace.createWorkspace"),
                icon: <Icon name="plus" />,
              },
            ]
          : []),
      ]}
    />
  );
}

export function WorkspaceSwitcher({
  org,
  workspace,
  tenancy,
  organizations,
  sidebarLinks,
  badges,
  openSurface,
  allowCreate,
  inbox,
  create,
  createOrg,
  open,
}: WorkspaceProps & {
  organizations: Schema<"SessionContext">["organizations"];
  sidebarLinks: readonly SurfaceLink[];
  badges?: ReadonlyMap<string, ResolvedOrganizationBadge>;
  openSurface: (_href: string) => void;
  allowCreate: boolean;
  inbox: boolean;
  create: () => void;
  createOrg: () => void;
  open: (_path: string) => void;
}) {
  return (
    <div className="workspace-switchers">
      {tenancy === "multi_organization" && (
        <OrganizationPicker
          org={org}
          organizations={organizations}
          badges={badges}
          onCreate={createOrg}
          onSwitch={(id) => {
            if (id === org.organization_id) return;
            const candidates = organizations.filter(
              (candidate) => candidate.organization_id === id,
            );
            const next = inbox
              ? inboxWorkspace(candidates)
              : defaultWorkspace(candidates);
            open(
              next
                ? workspacePath(
                    tenancy,
                    next.org,
                    next.workspace,
                    inbox ? "inbox" : undefined,
                  )
                : `/organization/${id}`,
            );
          }}
        />
      )}
      <WorkspacePicker
        org={org}
        workspace={workspace}
        onCreate={allowCreate ? create : undefined}
        onSwitch={(next) =>
          open(workspacePath(tenancy, org, next, inbox ? "inbox" : undefined))
        }
      />
      <OrganizationBadgeStrip
        badge={badges?.get(org.organization_id)}
        navigation={sidebarLinks}
        open={openSurface}
        showLabel={tenancy !== "multi_organization"}
      />
    </div>
  );
}

import { useLocale } from "../i18n/provider";
import type { Schema } from "../api/session";
import { Combobox, Icon, WorkspaceMark } from "../components/ui";
import type { WorkspaceProps } from "../pages/Workspace";
import { defaultWorkspace, inboxWorkspace, workspacePath } from "../routes";
import {
  surfaceOptions,
  type ResolvedOrganizationBadge,
  type SurfaceLink,
} from "./extension-surfaces";
import {
  OrganizationBadgeStrip,
  OrganizationOptionLabel,
} from "./SurfaceActions";

const createWorkspace = "create-workspace";
const createOrganization = "create-organization";

export function WorkspaceSwitcher({
  org,
  workspace,
  tenancy,
  organizations,
  orgLinks,
  badges,
  openSurface,
  allowCreate,
  inbox,
  create,
  createOrg,
  open,
}: WorkspaceProps & {
  organizations: Schema<"SessionContext">["organizations"];
  orgLinks: readonly SurfaceLink[];
  badges?: ReadonlyMap<string, ResolvedOrganizationBadge>;
  openSurface: (_href: string) => void;
  allowCreate: boolean;
  inbox: boolean;
  create: () => void;
  createOrg: () => void;
  open: (_path: string) => void;
}) {
  const { t } = useLocale();
  const extensions = surfaceOptions(orgLinks);
  const activeBadge = badges?.get(org.organization_id);
  return (
    <div className="workspace-switchers">
      <Combobox
        aria-label={t("nav.switchWorkspace")}
        className="workspace-switcher"
        value={workspace.workspace_id}
        onValueChange={(id) => {
          if (id === createWorkspace) {
            create();
            return;
          }
          const next = org.workspaces.find((item) => item.workspace_id === id);
          if (next)
            open(
              workspacePath(tenancy, org, next, inbox ? "inbox" : undefined),
            );
        }}
        options={[
          ...org.workspaces.map((item) => ({
            value: item.workspace_id,
            label: item.name,
            icon: <WorkspaceMark name={item.name} />,
            description:
              item.lifecycle !== "active"
                ? t("workspace.archivedReadOnly")
                : undefined,
          })),
          ...(allowCreate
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
      {tenancy === "multi_organization" ? (
        <>
          <Combobox
            aria-label={t("nav.switchOrganization")}
            className="organization-switcher"
            value={org.organization_id}
            onValueChange={(id) => {
              const extension = extensions.find(({ value }) => value === id);
              if (extension) return openSurface(extension.href);
              if (id === createOrganization) {
                createOrg();
                return;
              }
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
            options={[
              ...organizations.map((candidate) => {
                const badge = badges?.get(candidate.organization_id);
                return {
                  value: candidate.organization_id,
                  label: candidate.name,
                  ...(badge
                    ? {
                        presentation: (
                          <OrganizationOptionLabel
                            name={candidate.name}
                            badge={badge}
                          />
                        ),
                      }
                    : {}),
                };
              }),
              ...extensions,
              {
                value: createOrganization,
                label: t("workspace.createOrganization"),
                icon: <Icon name="plus" />,
              },
            ]}
          />
          <OrganizationBadgeStrip
            badge={activeBadge}
            open={openSurface}
            showLabel={false}
          />
        </>
      ) : (
        <OrganizationBadgeStrip badge={activeBadge} open={openSurface} />
      )}
    </div>
  );
}

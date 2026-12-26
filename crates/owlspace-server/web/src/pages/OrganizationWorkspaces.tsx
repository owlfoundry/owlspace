import { useState } from "react";
import { Link, useLocation } from "react-router";
import { api, reloadSession, required } from "../api/session";
import {
  Button,
  Dialog,
  Field,
  Icon,
  Input,
  Option,
  Pill,
  Select,
  SettingsCard,
  WorkspaceMark,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { authorized, OperationForm } from "../components/ui/Operations";
import { field } from "../components/ui/action";
import { useLocale } from "../i18n/provider";
import { settingsPath, type Workspace } from "../routes";
import { isOrgAdmin, WorkspaceHeading, type WorkspaceProps } from "./Workspace";

export function OrganizationWorkspacesSection({
  org,
  tenancy,
}: Pick<WorkspaceProps, "org" | "tenancy">) {
  const { t } = useLocale();
  const where = useLocation();
  const [dialog, setDialog] = useState<
    | { action: "create" }
    | { action: "archive" | "reopen" | "delete"; target: Workspace }
    | null
  >(null);
  if (!isOrgAdmin(org)) return null;
  const organizationWrite = !org.suspended;
  const root = { org: org.organization_id };
  const labels = {
    create: t("org.createWorkspace"),
    archive: t("org.archiveWorkspace"),
    reopen: t("org.reopenWorkspace"),
    delete: t("org.deleteWorkspace"),
  };
  return (
    <>
      <SettingsCard
        kind="collection"
        title={t("org.workspaces")}
        detail={t("org.workspacesDetail")}
        actions={
          organizationWrite && (
            <Button
              size="sm"
              variant="primary"
              icon={<Icon name="plus" />}
              onClick={() => setDialog({ action: "create" })}
            >
              {labels.create}
            </Button>
          )
        }
      >
        <ul className="settings-list collection-list">
          {org.workspaces
            .filter((item) => item.lifecycle !== "deleted")
            .map((item) => (
              <li className="row spread operation-wrap" key={item.workspace_id}>
                <div className="row">
                  <WorkspaceMark name={item.name} />
                  <Link
                    to={settingsPath(tenancy, org, item, "general")}
                    state={where.state}
                  >
                    <strong>
                      <bdi>{item.name}</bdi>
                    </strong>
                  </Link>
                  {item.is_default && <Pill>{t("org.defaultWorkspace")}</Pill>}
                  {item.lifecycle === "archived" && (
                    <Pill>{t("org.archived")}</Pill>
                  )}
                </div>
                {!item.is_default && (
                  <ActionMenu
                    label={t("org.workspaceActions", { name: item.name })}
                  >
                    {organizationWrite && (
                      <Button
                        variant="quiet"
                        onClick={() =>
                          setDialog({
                            action:
                              item.lifecycle === "active"
                                ? "archive"
                                : "reopen",
                            target: item,
                          })
                        }
                      >
                        {t(
                          item.lifecycle === "active"
                            ? "org.archive"
                            : "org.reopen",
                        )}
                      </Button>
                    )}
                    <Button
                      variant="quiet-danger"
                      onClick={() =>
                        setDialog({ action: "delete", target: item })
                      }
                    >
                      {t("org.delete")}
                    </Button>
                  </ActionMenu>
                )}
              </li>
            ))}
        </ul>
      </SettingsCard>
      {dialog && (
        <Dialog
          open
          title={labels[dialog.action]}
          close={() => setDialog(null)}
        >
          <OperationForm
            label={labels[dialog.action]}
            onSubmit={async (data) => {
              if (dialog.action === "create") {
                const access = field(data, "default_access");
                if (
                  !organizationWrite ||
                  (access !== "read" && access !== "write" && access !== "none")
                )
                  return;
                required(
                  await api.POST(
                    "/api/browser/organizations/{org}/workspaces",
                    {
                      params: { path: root },
                      body: {
                        name: field(data, "name"),
                        default_access: access,
                      },
                    },
                  ),
                );
              } else {
                const params = {
                  path: { ...root, workspace: dialog.target.workspace_id },
                };
                if (dialog.action === "delete") {
                  authorized(
                    await api.DELETE(
                      "/api/browser/organizations/{org}/workspaces/{workspace}",
                      { params },
                    ),
                  );
                } else if (organizationWrite) {
                  authorized(
                    dialog.action === "archive"
                      ? await api.POST(
                          "/api/browser/organizations/{org}/workspaces/{workspace}/archive",
                          { params },
                        )
                      : await api.POST(
                          "/api/browser/organizations/{org}/workspaces/{workspace}/reopen",
                          { params },
                        ),
                  );
                }
              }
              setDialog(null);
              await reloadSession();
            }}
          >
            {dialog.action === "create" ? (
              <>
                <Field label={t("org.workspaceName")}>
                  <Input name="name" required autoFocus />
                </Field>
                <Field label={t("org.defaultAccess")}>
                  <Select name="default_access" defaultValue="write">
                    <Option value="none">{t("org.accessInvite")}</Option>
                    <Option value="read">{t("org.accessRead")}</Option>
                    <Option value="write">{t("org.accessWrite")}</Option>
                  </Select>
                </Field>
              </>
            ) : (
              <p>
                {t(
                  dialog.action === "delete"
                    ? "org.deleteWarning"
                    : dialog.action === "archive"
                      ? "org.archiveWarning"
                      : "org.reopenWarning",
                  { name: dialog.target.name },
                )}
              </p>
            )}
          </OperationForm>
        </Dialog>
      )}
    </>
  );
}

export function OrganizationWorkspaces({
  org,
  tenancy,
}: Pick<WorkspaceProps, "org" | "tenancy">) {
  const { t } = useLocale();
  if (!isOrgAdmin(org)) return null;
  return (
    <div className="settings-stack">
      <WorkspaceHeading title={t("org.workspaces")} />
      <OrganizationWorkspacesSection org={org} tenancy={tenancy} />
    </div>
  );
}

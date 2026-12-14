import { useState } from "react";
import { Link, useNavigate } from "react-router";
import { workspaceCapabilities } from "../api/capabilities";
import { api, reloadSession, required } from "../api/session";
import {
  Button,
  Dialog,
  Field,
  Input,
  Option,
  Pill,
  Select,
  SettingsCard,
} from "../components/ui";
import { authorized, OperationForm } from "../components/ui/Operations";
import { field } from "../components/ui/action";
import { useLocale } from "../i18n/provider";
import { settingsPath, type Workspace } from "../routes";
import type { WorkspaceProps } from "./Workspace";

export function OrganizationWorkspaces({
  org,
  workspace,
  tenancy,
}: WorkspaceProps) {
  const { t } = useLocale();
  const navigate = useNavigate();
  const [dialog, setDialog] = useState<
    | { action: "create" }
    | { action: "archive" | "reopen" | "delete"; target: Workspace }
    | null
  >(null);
  const { organizationAdmin, organizationWrite } = workspaceCapabilities(
    org,
    workspace,
  );
  if (!organizationAdmin) return null;
  const defaultWorkspace = org.workspaces.find((item) => item.is_default);
  const root = { org: org.organization_id };
  const labels = {
    create: t("org.createWorkspace"),
    archive: t("org.archiveWorkspace"),
    reopen: t("org.reopenWorkspace"),
    delete: t("org.deleteWorkspace"),
  };
  return (
    <SettingsCard
      title={t("org.workspaces")}
      actions={
        organizationWrite && (
          <Button onClick={() => setDialog({ action: "create" })}>
            {labels.create}
          </Button>
        )
      }
    >
      <ul className="people organization-workspaces">
        {org.workspaces
          .filter((item) => item.lifecycle !== "deleted")
          .map((item) => (
            <li className="row spread operation-wrap" key={item.workspace_id}>
              <div className="row">
                <Link to={settingsPath(tenancy, org, item, "general")}>
                  {item.name}
                </Link>
                <Pill>
                  {t(
                    item.is_default
                      ? "org.defaultWorkspace"
                      : item.lifecycle === "active"
                        ? "org.active"
                        : "org.archived",
                  )}
                </Pill>
              </div>
              {!item.is_default && (
                <div className="row">
                  {organizationWrite &&
                    (item.lifecycle === "active" ? (
                      <Button
                        variant="quiet"
                        onClick={() =>
                          setDialog({ action: "archive", target: item })
                        }
                      >
                        {t("org.archive")}
                      </Button>
                    ) : (
                      <Button
                        variant="quiet"
                        onClick={() =>
                          setDialog({ action: "reopen", target: item })
                        }
                      >
                        {t("org.reopen")}
                      </Button>
                    ))}
                  <Button
                    variant="quiet"
                    onClick={() =>
                      setDialog({ action: "delete", target: item })
                    }
                  >
                    {t("org.delete")}
                  </Button>
                </div>
              )}
            </li>
          ))}
      </ul>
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
                  if (
                    dialog.target.workspace_id === workspace.workspace_id &&
                    defaultWorkspace
                  ) {
                    navigate(
                      settingsPath(
                        tenancy,
                        org,
                        defaultWorkspace,
                        "organization",
                      ),
                      { replace: true },
                    );
                  }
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
    </SettingsCard>
  );
}

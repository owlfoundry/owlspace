import { codeLabel, roleLabels } from "../i18n/labels";
import { workspaceCapabilities } from "../api/capabilities";
import { LanguagePicker } from "../i18n/LanguagePicker";
import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useNavigate } from "react-router";
import {
  api,
  ensureOk,
  queryClient,
  reloadSession,
  required,
  type Schema,
} from "../api/session";
import {
  Avatar,
  Button,
  Dialog,
  ErrorState,
  Field,
  FormActions,
  Input,
  Pill,
  SettingRow,
  SettingsCard,
  Select,
  Option,
  Toast,
  ToggleSwitch,
  WorkspaceMark,
} from "../components/ui";
import { GuardPolicy } from "../components/LoopGuard";
import { readable } from "../api/workspace";
import { ChannelCreationPolicy } from "./discussions/Settings";
import { ProjectPicker } from "../components/ProjectPicker";
import { field, useAction } from "../components/ui/action";
import {
  workspacePath,
  type Org,
  type Tenancy,
  type Workspace,
} from "../routes";
import { ThemePicker } from "../theme";
import { PasswordForm, signOut } from "./Auth";

export type WorkspaceProps = {
  org: Org;
  workspace: Workspace;
  tenancy: Tenancy;
};
export const isOrgAdmin = (org: Org) =>
  org.role === "admin" || org.role === "owner";
export const canManageWorkspace = (org: Org, workspace: Workspace) =>
  workspaceCapabilities(org, workspace).machinesManage;
export const isReadOnly = (org: Org, workspace: Workspace) =>
  workspaceCapabilities(org, workspace).readOnly;

export function WorkspaceHeading({
  title,
  detail,
  children,
}: {
  title: string;
  detail?: string;
  children?: React.ReactNode;
}) {
  return (
    <header className="page-heading">
      <div>
        <h1>{title}</h1>
        {detail && <p className="lead">{detail}</p>}
      </div>
      {children}
    </header>
  );
}

export function Overview({ org, workspace, tenancy }: WorkspaceProps) {
  const { t } = useLocale();
  return (
    <>
      <WorkspaceHeading
        title={t("workspace.workspaceOverview")}
        detail={t("workspace.overviewDetail", { name: workspace.name })}
      />
      <section className="workspace-summary panel">
        <div className="row spread">
          <div className="row">
            <WorkspaceMark name={workspace.name} />
            <div>
              <h2>{workspace.name}</h2>
              <p>{org.name}</p>
            </div>
          </div>
          <Pill
            tone={
              workspace.lifecycle === "active" && !org.suspended
                ? "success"
                : "warning"
            }
          >
            {org.suspended
              ? t("workspace.suspended")
              : codeLabel(t, workspace.lifecycle)}
          </Pill>
        </div>
        <dl className="metadata">
          <div>
            <dt>{t("workspace.yourAccess")}</dt>
            <dd>
              <Pill>{t(roleLabels[workspace.effective_role])}</Pill>
            </dd>
          </div>
          <div>
            <dt>{t("workspace.defaultAccess")}</dt>
            <dd>
              {t(
                workspace.default_access === "write"
                  ? "org.accessWrite"
                  : workspace.default_access === "read"
                    ? "org.accessRead"
                    : "org.accessInvite",
              )}
            </dd>
          </div>
          <div>
            <dt>{t("workspace.workspaceType")}</dt>
            <dd>
              {workspace.is_default
                ? t("workspace.defaultWorkspace")
                : t("workspace.additionalWorkspace")}
            </dd>
          </div>
        </dl>
      </section>
      <section className="section">
        <h2>{t("workspace.manageThisWorkspace")}</h2>
        <div className="tiles">
          <Link
            className="tile panel"
            to={workspacePath(tenancy, org, workspace, "members")}
          >
            <strong>
              {t("settings.members")} <span aria-hidden="true">↗</span>
            </strong>
            <span>{t("workspace.seeWhoHasAccessAndManageInvitations")}</span>
          </Link>
          <Link
            className="tile panel"
            to={workspacePath(tenancy, org, workspace, "settings")}
          >
            <strong>
              {t("workspace.workspaceSettings")}{" "}
              <span aria-hidden="true">↗</span>
            </strong>
            <span>{t("workspace.viewAccessNamingAndLifecycleSettings")}</span>
          </Link>
        </div>
      </section>
      <section className="section">
        <h2>{t("workspace.connectFromYourTerminal")}</h2>
        <p>{t("workspace.enrollALocalMachineAndConnectThe")}</p>
        <Link
          className="button"
          to={`${workspacePath(tenancy, org, workspace, "fleet")}${org.suspended || org.role === "viewer" ? "" : "?setup=1"}`}
        >
          {t("workspace.openFleetSetup")}
        </Link>
      </section>
    </>
  );
}

export function CreateWorkspace({
  open,
  close,
  org,
  tenancy,
}: {
  open: boolean;
  close: () => void;
  org: Org;
  tenancy: Tenancy;
}) {
  const { t } = useLocale();
  return (
    <Dialog open={open} close={close} title={t("workspace.createWorkspace")}>
      {open && (
        <WorkspaceCreationForm org={org} tenancy={tenancy} close={close} />
      )}
    </Dialog>
  );
}
function WorkspaceCreationForm({
  org,
  tenancy,
  close,
}: {
  org: Org;
  tenancy: Tenancy;
  close: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const navigate = useNavigate();
  return (
    <form
      className="stack"
      onSubmit={(event) => {
        event.preventDefault();
        const name = field(new FormData(event.currentTarget), "name");
        void action.run(async () => {
          const created = required(
            await api.POST("/api/browser/organizations/{org}/workspaces", {
              params: { path: { org: org.organization_id } },
              body: { name },
            }),
          );
          await reloadSession();
          close();
          navigate(
            `${tenancy === "multi_organization" ? `/${org.organization_id}` : ""}/${created.workspace_id}`,
          );
        });
      }}
    >
      <Field label={t("org.workspaceName")}>
        <Input name="name" required autoFocus />
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        {t("workspace.createWorkspace")}
      </Button>
    </form>
  );
}

export function CreateOrganization({
  open,
  close,
}: {
  open: boolean;
  close: () => void;
}) {
  const { t } = useLocale();
  return (
    <Dialog open={open} close={close} title={t("workspace.createOrganization")}>
      {open && <OrganizationCreationForm close={close} />}
    </Dialog>
  );
}
function OrganizationCreationForm({ close }: { close: () => void }) {
  const { t } = useLocale();
  const action = useAction();
  const navigate = useNavigate();
  return (
    <form
      className="stack"
      onSubmit={(event) => {
        event.preventDefault();
        const name = field(new FormData(event.currentTarget), "name");
        void action.run(async () => {
          const created = required(
            await api.POST("/api/browser/organizations", { body: { name } }),
          );
          await reloadSession();
          close();
          navigate(
            `/${created.organization_id}/${created.default_workspace_id}`,
          );
        });
      }}
    >
      <Field label={t("workspace.organizationName")}>
        <Input name="name" required autoFocus />
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        {t("workspace.createOrganization")}
      </Button>
    </form>
  );
}

export function WorkspaceSettings({
  org,
  workspace,
  tenancy,
  page = "general",
}: WorkspaceProps & { page?: "general" | "limits" | "organization" }) {
  const { t } = useLocale();
  const [create, setCreate] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [message, setMessage] = useState("");
  const rename = useAction();
  const lifecycle = useAction();
  const orgRename = useAction();
  const workspaceAdmin = canManageWorkspace(org, workspace);
  const readOnly = isReadOnly(org, workspace) || !workspaceAdmin;
  const path = { org: org.organization_id, workspace: workspace.workspace_id };
  const active = workspace.lifecycle === "active";
  const canEditProjects =
    active &&
    !org.suspended &&
    org.role !== "viewer" &&
    workspace.effective_role !== "viewer";
  return (
    <div className="settings-page">
      <WorkspaceHeading
        title={
          page === "general"
            ? t("settings.general")
            : page === "limits"
              ? t("settings.limits")
              : t("settings.organization")
        }
      />
      {readOnly && (
        <p className="callout">
          {org.suspended
            ? t("workspace.thisOrganizationIsSuspendedSettingsAreRead")
            : !workspaceAdmin
              ? t("workspace.yourCurrentRoleHasReadOnlyAccess")
              : t("workspace.thisWorkspaceIsArchivedReopenItTo")}
        </p>
      )}
      {page === "general" && (
        <>
          <SettingsCard title={t("settings.general")}>
            <form
              className="settings-card-form"
              onSubmit={(event) => {
                event.preventDefault();
                const data = new FormData(event.currentTarget);
                const name = field(data, "name");
                const access = field(data, "default_access");
                if (
                  access !== "none" &&
                  access !== "read" &&
                  access !== "write"
                )
                  return;
                void rename.run(async () => {
                  ensureOk(
                    (
                      await api.PATCH(
                        "/api/browser/organizations/{org}/workspaces/{workspace}",
                        {
                          params: { path },
                          body: { name, default_access: access },
                        },
                      )
                    ).response,
                  );
                  await reloadSession();
                  setMessage(t("workspace.saved"));
                });
              }}
            >
              <SettingRow label={t("org.workspaceName")}>
                <Input
                  name="name"
                  defaultValue={workspace.name}
                  disabled={readOnly}
                  required
                />
              </SettingRow>
              <SettingRow label={t("org.defaultAccess")}>
                <Select
                  name="default_access"
                  defaultValue={workspace.default_access}
                  disabled={readOnly || rename.pending}
                >
                  <Option value="none">{t("org.accessInvite")}</Option>
                  <Option value="read">{t("org.accessRead")}</Option>
                  <Option value="write">{t("org.accessWrite")}</Option>
                </Select>
              </SettingRow>
              <ErrorState error={rename.error} />
              {!readOnly && (
                <FormActions>
                  <Button
                    variant="primary"
                    type="submit"
                    disabled={rename.pending}
                  >
                    {t("common.save")}
                  </Button>
                </FormActions>
              )}
            </form>
          </SettingsCard>
          <SettingsCard title={t("fleet.projects")}>
            <ProjectPicker
              scope={path}
              label={t("fleet.projectDefault")}
              canSelect={canEditProjects}
              canManageProjects={canEditProjects}
            />
          </SettingsCard>
          <SettingsCard title={t("workspace.lifecycle")}>
            <SettingRow
              label={active ? t("org.active") : t("org.archived")}
              hint={
                workspace.is_default
                  ? t("workspace.theDefaultWorkspaceStaysAvailableForNew")
                  : t("workspace.archivedWorkspacesRemainVisibleWithReadOnly")
              }
            >
              {isOrgAdmin(org) && !org.suspended && !workspace.is_default && (
                <Button
                  variant={active ? "danger" : "secondary"}
                  onClick={() => setConfirm(true)}
                >
                  {active
                    ? t("workspace.archiveWorkspace")
                    : t("workspace.reopenWorkspace")}
                </Button>
              )}
            </SettingRow>
          </SettingsCard>
        </>
      )}
      {page === "organization" && (
        <>
          <SettingsCard
            title={t("organization")}
            detail={t("org.settingsSummary", {
              name: org.name,
              role: t(roleLabels[org.role]),
            })}
          >
            {!org.suspended &&
              isOrgAdmin(org) &&
              tenancy === "multi_organization" && (
                <form
                  className="settings-card-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    const name = field(
                      new FormData(event.currentTarget),
                      "name",
                    );
                    void orgRename.run(async () => {
                      ensureOk(
                        (
                          await api.PATCH("/api/browser/organizations/{org}", {
                            params: { path: { org: path.org } },
                            body: { name },
                          })
                        ).response,
                      );
                      await reloadSession();
                      setMessage(t("workspace.orgRenamed"));
                    });
                  }}
                >
                  <SettingRow label={t("workspace.organizationName")}>
                    <Input name="name" defaultValue={org.name} required />
                  </SettingRow>
                  <ErrorState error={orgRename.error} />
                  <FormActions>
                    <Button type="submit" disabled={orgRename.pending}>
                      {t("workspace.saveOrganizationName")}
                    </Button>
                  </FormActions>
                </form>
              )}
            {tenancy === "multi_organization" && (
              <FormActions>
                <Button onClick={() => setCreate(true)}>
                  {t("workspace.createOrganization")}
                </Button>
              </FormActions>
            )}
          </SettingsCard>
        </>
      )}
      {page === "limits" && workspace.effective_role === "admin" && (
        <>
          <ChannelCreationPolicy scope={path} editable={!readOnly} />
          <GuardPolicy
            scope={path}
            canReadOrg={isOrgAdmin(org)}
            editable={!readOnly}
          />
        </>
      )}
      {page === "organization" && isOrgAdmin(org) && (
        <GuardPolicy scope={path} organization editable={!org.suspended} />
      )}
      <CreateOrganization open={create} close={() => setCreate(false)} />
      <Dialog
        open={confirm}
        close={() => setConfirm(false)}
        title={
          active
            ? t("workspace.archiveWorkspace2")
            : t("workspace.reopenWorkspace2")
        }
      >
        <p>
          {active
            ? t("workspace.existingMembersKeepReadAccessNewWrites")
            : t("workspace.thisRestoresWritesForMembersWithAccess")}
        </p>
        <ErrorState error={lifecycle.error} />
        <Button
          variant={active ? "danger" : "primary"}
          disabled={lifecycle.pending}
          onClick={() =>
            void lifecycle.run(async () => {
              ensureOk(
                (
                  await (active
                    ? api.POST(
                        "/api/browser/organizations/{org}/workspaces/{workspace}/archive",
                        { params: { path } },
                      )
                    : api.POST(
                        "/api/browser/organizations/{org}/workspaces/{workspace}/reopen",
                        { params: { path } },
                      ))
                ).response,
              );
              setConfirm(false);
              await reloadSession();
              setMessage(
                active ? t("workspace.archived") : t("workspace.reopened"),
              );
            })
          }
        >
          {active
            ? t("workspace.archiveWorkspace")
            : t("workspace.reopenWorkspace")}
        </Button>
      </Dialog>
      <Toast message={message} />
    </div>
  );
}

export function Account({
  session,
  local,
}: {
  session: Schema<"SessionContext">;
  local: boolean;
}) {
  const { t } = useLocale();
  const profile = useAction();
  const logout = useAction();
  const [message, setMessage] = useState("");
  return (
    <div className="settings-page">
      <WorkspaceHeading title={t("settings.account")} />
      <PresencePreference account={session.account_id} />
      <SettingsCard
        title={t("account.profile")}
        detail={session.email ?? t("workspace.noEmailAvailable")}
        actions={<Avatar name={session.display_name} />}
      >
        <form
          className="settings-card-form"
          onSubmit={(event) => {
            event.preventDefault();
            const display_name = field(
              new FormData(event.currentTarget),
              "display_name",
            );
            void profile.run(async () => {
              ensureOk(
                (await api.PATCH("/api/browser/me", { body: { display_name } }))
                  .response,
              );
              await reloadSession();
              setMessage(t("workspace.profileSaved"));
            });
          }}
        >
          <SettingRow label={t("auth.name")}>
            <Input
              name="display_name"
              defaultValue={session.display_name}
              required
            />
          </SettingRow>
          <ErrorState error={profile.error} />
          <FormActions>
            <Button type="submit" variant="primary" disabled={profile.pending}>
              {t("account.saveProfile")}
            </Button>
          </FormActions>
        </form>
      </SettingsCard>
      <SettingsCard title={t("account.appearance")}>
        <SettingRow label={t("settings.theme")}>
          <ThemePicker />
        </SettingRow>
        <SettingRow label={t("language")}>
          <LanguagePicker />
        </SettingRow>
      </SettingsCard>
      {local && (
        <SettingsCard title={t("auth.changePassword")}>
          <PasswordForm />
        </SettingsCard>
      )}
      <SettingsCard title={t("account.session")}>
        <SettingRow
          label={t("account.browser")}
          hint={t("account.signOutDrafts")}
        >
          <Button
            disabled={logout.pending}
            onClick={() => void logout.run(signOut)}
          >
            {t("nav.signOut")}
          </Button>
        </SettingRow>
        <ErrorState error={logout.error} />
      </SettingsCard>
      <Toast message={message} />
    </div>
  );
}

function PresencePreference({ account }: { account: string }) {
  const { t } = useLocale();
  const queryKey = ["notification-preferences", account];
  const query = useQuery({
    queryKey,
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/notification-preferences", { signal }),
      ),
  });
  const action = useAction();
  const preferences = readable(query);
  return (
    <SettingsCard title={t("account.presence")}>
      <ErrorState error={query.error ?? action.error} />
      {preferences && (
        <SettingRow
          label={t("account.offline")}
          hint={t("account.offlineDetail")}
        >
          <ToggleSwitch
            checked={preferences.appear_offline ?? false}
            disabled={action.pending}
            onChange={({ target }) => {
              const appear_offline = target.checked;
              void action.run(async () => {
                const next = required(
                  await api.PATCH("/api/browser/notification-preferences", {
                    body: { appear_offline },
                  }),
                );
                queryClient.setQueryData(queryKey, next);
              });
            }}
          />
        </SettingRow>
      )}
    </SettingsCard>
  );
}

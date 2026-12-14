import { LabelManager } from "../components/LabelManager";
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
  settingsPath,
  workspacePath,
  type Org,
  type Tenancy,
  type Workspace,
} from "../routes";
import { ThemePicker } from "../theme";
import { ChangePasswordDialog, signOut } from "./Auth";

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
  children,
}: WorkspaceProps & {
  page?: "general" | "limits" | "organization";
  children?: React.ReactNode;
}) {
  const { t } = useLocale();
  const [create, setCreate] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [message, setMessage] = useState("");
  const rename = useAction();
  const [draftName, setDraftName] = useState<string>();
  const [draftAccess, setDraftAccess] = useState<string>();
  const lifecycle = useAction();
  const orgRename = useAction();
  const [organizationName, setOrganizationName] = useState<string>();
  const workspaceAdmin = canManageWorkspace(org, workspace);
  const readOnly = isReadOnly(org, workspace) || !workspaceAdmin;
  const path = { org: org.organization_id, workspace: workspace.workspace_id };
  const active = workspace.lifecycle === "active";
  const basicsDirty =
    (draftName ?? workspace.name) !== workspace.name ||
    (draftAccess ?? workspace.default_access) !== workspace.default_access;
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
              : org.name
        }
        detail={
          page === "organization" ? t(roleLabels[org.role]) : workspace.name
        }
      />
      {readOnly && page !== "organization" && (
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
          <SettingsCard title={t("workspace.basics")}>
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
                  setDraftName(undefined);
                  setDraftAccess(undefined);
                  setMessage(t("workspace.saved"));
                });
              }}
            >
              <SettingRow label={t("org.workspaceName")}>
                <Input
                  name="name"
                  controlSize="md"
                  value={draftName ?? workspace.name}
                  onChange={(event) => setDraftName(event.currentTarget.value)}
                  disabled={readOnly || rename.pending}
                  required
                />
              </SettingRow>
              <SettingRow label={t("org.defaultAccess")}>
                <Select
                  name="default_access"
                  controlSize="md"
                  value={draftAccess ?? workspace.default_access}
                  onValueChange={setDraftAccess}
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
                    variant={basicsDirty ? "primary" : "secondary"}
                    type="submit"
                    disabled={rename.pending || !basicsDirty}
                  >
                    {t("common.save")}
                  </Button>
                </FormActions>
              )}
            </form>
          </SettingsCard>
          <LabelManager
            scope={path}
            canWrite={workspaceCapabilities(org, workspace).workspaceWrite}
          />
          <SettingsCard title={t("fleet.projects")}>
            <ProjectPicker
              scope={path}
              label={t("fleet.projectDefault")}
              canSelect={canEditProjects}
              canManageProjects={canEditProjects}
            />
          </SettingsCard>
          <ChannelCreationPolicy scope={path} editable={!readOnly} />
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
      {page === "organization" && tenancy === "multi_organization" && (
        <>
          <SettingsCard title={t("org.name")}>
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
                      setOrganizationName(undefined);
                      setMessage(t("workspace.orgRenamed"));
                    });
                  }}
                >
                  <SettingRow label={t("workspace.organizationName")}>
                    <Input
                      name="name"
                      controlSize="md"
                      value={organizationName ?? org.name}
                      onChange={(event) =>
                        setOrganizationName(event.currentTarget.value)
                      }
                      required
                    />
                  </SettingRow>
                  <ErrorState error={orgRename.error} />
                  <FormActions>
                    <Button
                      type="submit"
                      disabled={
                        orgRename.pending ||
                        !organizationName?.trim() ||
                        organizationName.trim() === org.name
                      }
                    >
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
          <GuardPolicy
            scope={path}
            canReadOrg={isOrgAdmin(org)}
            editable={!readOnly}
          />
        </>
      )}
      {page === "organization" && isOrgAdmin(org) && (
        <>
          {children}
          <section className="stack organization-defaults">
            <h2>{t("webhooks.organizationDefaults")}</h2>
            <GuardPolicy scope={path} organization editable={!org.suspended} />
            <SettingsCard title={t("settings.webhooks")}>
              <SettingRow label={t("org.webhookDefaults")}>
                <Link
                  className="button button--secondary button--sm"
                  to={`${settingsPath(tenancy, org, workspace, "webhooks")}?scope=organization`}
                >
                  {t("org.manageWebhookDefaults")}
                </Link>
              </SettingRow>
            </SettingsCard>
          </section>
        </>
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
  const [draft, setDraft] = useState<string>();
  const [password, setPassword] = useState(false);
  const dirty =
    draft !== undefined &&
    !!draft.trim() &&
    draft.trim() !== session.display_name;
  return (
    <div className="settings-page account-page">
      <WorkspaceHeading title={t("settings.account")} />
      <section
        className="settings-card account-identity"
        aria-label={t("account.profile")}
      >
        <Avatar name={session.display_name} size="lg" />
        {draft === undefined ? (
          <div className="account-identity-body">
            <strong>
              <bdi>{session.display_name}</bdi>
            </strong>
            <span className="muted">
              <bdi>{session.email ?? t("workspace.noEmailAvailable")}</bdi>
            </span>
          </div>
        ) : (
          <div className="account-identity-body">
            <form
              className="row operation-wrap"
              onSubmit={(event) => {
                event.preventDefault();
                if (!dirty) return;
                void profile.run(async () => {
                  ensureOk(
                    (
                      await api.PATCH("/api/browser/me", {
                        body: { display_name: draft.trim() },
                      })
                    ).response,
                  );
                  await reloadSession();
                  setDraft(undefined);
                  setMessage(t("workspace.profileSaved"));
                });
              }}
            >
              <Input
                controlSize="md"
                aria-label={t("auth.name")}
                autoFocus
                value={draft}
                disabled={profile.pending}
                onChange={(event) => setDraft(event.currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === "Escape" && !profile.pending)
                    setDraft(undefined);
                }}
                required
              />
              <Button
                type="submit"
                variant="primary"
                disabled={profile.pending || !dirty}
              >
                {t("common.save")}
              </Button>
              <Button
                variant="quiet"
                disabled={profile.pending}
                onClick={() => setDraft(undefined)}
              >
                {t("common.cancel")}
              </Button>
            </form>
            <span className="muted">
              <bdi>{session.email ?? t("workspace.noEmailAvailable")}</bdi>
            </span>
            <ErrorState error={profile.error} />
          </div>
        )}
        {draft === undefined && (
          <Button size="sm" onClick={() => setDraft(session.display_name)}>
            {t("account.edit")}
          </Button>
        )}
      </section>
      <SettingsCard title={t("account.preferences")}>
        <SettingRow label={t("settings.theme")}>
          <ThemePicker />
        </SettingRow>
        <SettingRow label={t("language")}>
          <LanguagePicker controlSize="md" />
        </SettingRow>
        <PresencePreference account={session.account_id} />
      </SettingsCard>
      <SettingsCard title={t("account.securitySession")}>
        {local && (
          <SettingRow label={t("auth.password")}>
            <Button onClick={() => setPassword(true)}>
              {t("auth.changePassword")}
            </Button>
          </SettingRow>
        )}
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
      {local && password && (
        <ChangePasswordDialog close={() => setPassword(false)} />
      )}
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
    <>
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
    </>
  );
}

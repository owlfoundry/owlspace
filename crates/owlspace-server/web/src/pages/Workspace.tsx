import { accountKey } from "../api/query-keys.ts";
import { InstallPreference } from "../platform/install";
import { useContext } from "react";
import { WorkBar, WorkBarSlots } from "../shell/WorkBar";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../components/ui/navigation-lock";
import { LabelManager } from "../components/LabelManager";
import { roleLabels } from "../i18n/labels";
import { workspaceCapabilities } from "../api/capabilities";
import { LanguagePicker } from "../i18n/LanguagePicker";
import { useLocale } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { useNavigate } from "react-router";
import {
  api,
  ensureOk,
  queryClient,
  refreshSessionAfterMutation,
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
  Icon,
  Input,
  Pill,
  SettingRow,
  SettingsCard,
  Select,
  Option,
  Toast,
  ToggleSwitch,
} from "../components/ui";
import { GuardPolicy } from "../components/LoopGuard";
import { readable } from "../api/workspace";
import { ChannelCreationPolicy } from "./discussions/Settings";
import { OrganizationPlanRow } from "./OrganizationPlan";
import { OrganizationWorkspacesSection } from "./OrganizationWorkspaces";
import {
  OrganizationNameFields,
  organizationNames,
} from "../components/OrganizationNameFields";
import { field, useAction } from "../components/ui/action";
import {
  workspacePath,
  type Org,
  type Tenancy,
  type Workspace,
} from "../routes";
import { ValidationError } from "../i18n/validation-error";
import { ThemePicker } from "../theme";
import { ChangePasswordDialog } from "./Auth";
import { useLocalNavigation } from "../shell/NavigationGuard";
import type { SettingsSignOut } from "../shell/SettingsShell";
import { OrganizationResourceUsage } from "./files/OrganizationResourceUsage";
import { OrganizationStorageQuotas } from "./files/OrganizationStorageQuotas";
import { PersonalStoragePreference } from "./files/PersonalStoragePreference";
import { WorkspaceUsageSummary } from "./files/WorkspaceUsageSummary";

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
  const bar = useContext(WorkBarSlots);
  if (bar)
    return (
      <>
        <WorkBar title={<bdi>{title}</bdi>}>{children}</WorkBar>
        {detail && <p className="lead">{detail}</p>}
      </>
    );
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

function useOpenCreatedScope(
  pending: boolean,
  close?: () => void,
  replace = false,
) {
  const navigate = useNavigate();
  const locked = useLocalNavigation()?.locked;
  const [destination, setDestination] = useState<string>();
  const open = useEffectEvent((path: string) => {
    close?.();
    void navigate(path, { replace });
  });
  useEffect(() => {
    // The creation dialog holds the shell lock until its mutation settles.
    if (!destination || pending || locked) return;
    setDestination(undefined);
    open(destination);
  }, [destination, pending, locked]);
  return setDestination;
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
  return (
    open && <WorkspaceCreationForm org={org} tenancy={tenancy} close={close} />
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
  const openCreated = useOpenCreatedScope(action.pending, close);
  return (
    <Dialog
      open
      close={close}
      title={t("workspace.createWorkspace")}
      dismissible={!action.pending}
    >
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
            openCreated(workspacePath(tenancy, org, created));
          });
        }}
      >
        <Field label={t("org.workspaceName")}>
          <Input name="name" required autoFocus disabled={action.pending} />
        </Field>
        <ErrorState error={action.error} quotaOrg={org.organization_id} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          {t("workspace.createWorkspace")}
        </Button>
      </form>
    </Dialog>
  );
}

export function CreateOrganization({
  open,
  close,
}: {
  open: boolean;
  close: () => void;
}) {
  return open && <OrganizationCreationForm close={close} />;
}
export function useOrganizationCreation({
  onCommitted,
  onOpened,
  replace,
}: {
  onCommitted?: (() => void) | undefined;
  onOpened?: (() => void) | undefined;
  replace: boolean;
}) {
  const action = useAction();
  const openCreated = useOpenCreatedScope(action.pending, onOpened, replace);
  const committed = useRef<Schema<"CreatedOrganization">>(undefined);
  const [created, setCreated] = useState(false);

  function submit(input?: Schema<"CreateOrganizationRequest">) {
    return action.run(async () => {
      let receipt = committed.current;
      if (!receipt) {
        if (!input) return;
        receipt = required(
          await api.POST("/api/browser/organizations", { body: input }),
        );
        committed.current = receipt;
        setCreated(true);
        onCommitted?.();
      }
      const session = await refreshSessionAfterMutation().catch(() => {
        throw new ValidationError("workspace.openCreatedOrganizationError");
      });
      const org = session?.organizations.find(
        ({ organization_id }) => organization_id === receipt.organization_id,
      );
      const workspace = org?.workspaces.find(
        ({ workspace_id }) => workspace_id === receipt.default_workspace_id,
      );
      if (!org || !workspace)
        throw new ValidationError("workspace.openCreatedOrganizationError");
      openCreated(
        workspacePath("multi_organization", org, workspace, "boards"),
      );
    });
  }
  return { submit, created, pending: action.pending, error: action.error };
}

export function OrganizationCreationForm({
  onCommitted,
  onOpened,
  initialName,
  close,
}: {
  onCommitted?: () => void;
  onOpened?: () => void;
  initialName?: string;
  close?: () => void;
}) {
  const { t } = useLocale();
  const { submit, created, pending, error } = useOrganizationCreation({
    onCommitted,
    onOpened: close ?? onOpened,
    replace: initialName !== undefined,
  });
  const form = (
    <form
      className="stack"
      onSubmit={(event) => {
        event.preventDefault();
        if (created) {
          void submit();
          return;
        }
        const { organization_name, ...workspace } = organizationNames(
          new FormData(event.currentTarget),
        );
        const name = organization_name ?? initialName;
        if (name) void submit({ name, ...workspace });
      }}
    >
      <OrganizationNameFields
        initialName={initialName}
        fallbackName={initialName}
        autoFocus={initialName === undefined}
        disabled={pending || created}
      />
      <ErrorState error={error} />
      <Button type="submit" variant="primary" disabled={pending}>
        {t(
          created
            ? pending
              ? "workspace.openingCreatedOrganization"
              : "workspace.openCreatedOrganization"
            : pending
              ? "workspace.creatingOrganization"
              : "workspace.createOrganization",
        )}
      </Button>
    </form>
  );
  return close ? (
    <Dialog
      open
      title={t("workspace.createOrganization")}
      close={close}
      dismissible={!pending}
    >
      {form}
    </Dialog>
  ) : (
    form
  );
}

export function WorkspaceSettings({
  org,
  workspace,
  page = "general",
}: WorkspaceProps & {
  page?: "general" | "limits";
}) {
  const { t } = useLocale();
  const [confirm, setConfirm] = useState(false);
  const [message, setMessage] = useState("");
  const rename = useAction();
  const [draftName, setDraftName] = useState<string>();
  const [draftAccess, setDraftAccess] = useState<string>();
  const lifecycle = useAction();
  const workspaceAdmin = canManageWorkspace(org, workspace);
  const readOnly = isReadOnly(org, workspace) || !workspaceAdmin;
  const path = { org: org.organization_id, workspace: workspace.workspace_id };
  const active = workspace.lifecycle === "active";
  const basicsDirty =
    (draftName ?? workspace.name) !== workspace.name ||
    (draftAccess ?? workspace.default_access) !== workspace.default_access;
  useNavigationDraft(page === "general" && !readOnly && basicsDirty);
  useNavigationLock(rename.pending);
  return (
    <div className="settings-stack">
      <WorkspaceHeading
        title={t(page === "general" ? "settings.general" : "settings.limits")}
      />
      {!isReadOnly(org, workspace) && !workspaceAdmin && (
        <p className="callout">
          {t("workspace.yourCurrentRoleHasReadOnlyAccess")}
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
          <ChannelCreationPolicy scope={path} editable={!readOnly} />
          <LabelManager
            scope={path}
            canWrite={workspaceCapabilities(org, workspace).workspaceWrite}
            collapsible
          />
          <details className="settings-disclosure">
            <summary>
              <span className="settings-disclosure-title">
                <span>{t("workspace.lifecycle")}</span>
              </span>
              <span className="settings-disclosure-meta">
                <Pill>{active ? t("org.active") : t("org.archived")}</Pill>
                <Icon name="chevron" className="settings-disclosure-chevron" />
              </span>
            </summary>
            <div className="settings-disclosure-body">
              <div className="settings-group">
                <SettingRow
                  label={active ? t("org.active") : t("org.archived")}
                  hint={
                    workspace.is_default
                      ? t("workspace.theDefaultWorkspaceStaysAvailableForNew")
                      : t(
                          "workspace.archivedWorkspacesRemainVisibleWithReadOnly",
                        )
                  }
                >
                  {isOrgAdmin(org) &&
                    !org.suspended &&
                    !workspace.is_default && (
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
              </div>
            </div>
          </details>
        </>
      )}
      {page === "limits" && workspace.effective_role === "admin" && (
        <>
          <WorkspaceUsageSummary scope={path} />
          <GuardPolicy
            scope={path}
            canReadOrg={isOrgAdmin(org)}
            editable={!readOnly}
          />
        </>
      )}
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

export function OrganizationGeneral({
  org,
  tenancy,
}: {
  org: Org;
  tenancy: Tenancy;
}) {
  const { t } = useLocale();
  const rename = useAction();
  const [draft, setDraft] = useState<string>();
  const editable =
    tenancy === "multi_organization" && isOrgAdmin(org) && !org.suspended;
  useNavigationDraft(editable && draft !== undefined && draft !== org.name);
  useNavigationLock(rename.pending);
  return (
    <div className="settings-stack">
      <WorkspaceHeading
        title={t("settings.general")}
        detail={t(roleLabels[org.role])}
      />
      <OrganizationPlanRow org={org} />
      <SettingsCard title={t("org.name")}>
        {editable ? (
          <form
            className="settings-card-form"
            onSubmit={(event) => {
              event.preventDefault();
              const name = field(new FormData(event.currentTarget), "name");
              void rename.run(async () => {
                ensureOk(
                  (
                    await api.PATCH("/api/browser/organizations/{org}", {
                      params: { path: { org: org.organization_id } },
                      body: { name },
                    })
                  ).response,
                );
                await reloadSession();
                setDraft(undefined);
              });
            }}
          >
            <SettingRow label={t("workspace.organizationName")}>
              <Input
                name="name"
                disabled={rename.pending}
                value={draft ?? org.name}
                onChange={({ currentTarget }) => setDraft(currentTarget.value)}
                required
              />
            </SettingRow>
            <ErrorState error={rename.error} />
            <FormActions>
              <Button
                type="submit"
                disabled={
                  rename.pending || !draft?.trim() || draft.trim() === org.name
                }
              >
                {t("workspace.saveOrganizationName")}
              </Button>
            </FormActions>
          </form>
        ) : (
          <div className="setting-row">
            <bdi>{org.name}</bdi>
          </div>
        )}
      </SettingsCard>
      <OrganizationWorkspacesSection org={org} tenancy={tenancy} />
    </div>
  );
}

export function OrganizationLimits({ org }: { org: Org }) {
  const { t } = useLocale();
  return (
    <div className="settings-stack">
      <WorkspaceHeading title={t("settings.orgLimits")} />
      <OrganizationResourceUsage org={org} />
      <OrganizationStorageQuotas org={org} editable={!org.suspended} />
      <GuardPolicy
        scope={{ org: org.organization_id }}
        editable={!org.suspended}
      />
    </div>
  );
}

export function Account({
  session,
  org,
  spaceFilesEnabled = false,
  local,
  signOut,
  onDirtyChange,
  onLockChange,
}: {
  session: Schema<"SessionContext">;
  org?: Org | undefined;
  spaceFilesEnabled?: boolean;
  local: boolean;
  signOut: SettingsSignOut;
  onDirtyChange: (_dirty: boolean) => void;
  onLockChange: (_locked: boolean) => void;
}) {
  const { t } = useLocale();
  const profile = useAction();
  const [message, setMessage] = useState("");
  const [draft, setDraft] = useState<string>();
  const [password, setPassword] = useState(false);
  const dirty = draft !== undefined && draft !== session.display_name;
  useEffect(() => onDirtyChange(dirty), [dirty, onDirtyChange]);
  useEffect(() => () => onDirtyChange(false), [onDirtyChange]);
  useEffect(
    () => onLockChange(profile.pending || password),
    [profile.pending, password, onLockChange],
  );
  useEffect(() => () => onLockChange(false), [onLockChange]);
  return (
    <div className="account-page">
      <WorkspaceHeading title={t("settings.account")} />
      <form
        className="account-identity"
        aria-label={t("account.profile")}
        onSubmit={(event) => {
          event.preventDefault();
          if (!draft?.trim() || !dirty) return;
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
        <Avatar name={session.display_name} size="lg" />
        <div className="account-identity-body">
          {draft === undefined ? (
            <strong>
              <bdi>{session.display_name}</bdi>
            </strong>
          ) : (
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
          )}
          <span className="muted">
            <bdi>{session.email ?? t("workspace.noEmailAvailable")}</bdi>
          </span>
        </div>
        {draft === undefined ? (
          <Button size="sm" onClick={() => setDraft(session.display_name)}>
            {t("account.edit")}
          </Button>
        ) : (
          <div className="row account-identity-actions">
            <Button
              size="sm"
              variant="quiet"
              disabled={profile.pending}
              onClick={() => setDraft(undefined)}
            >
              {t("common.cancel")}
            </Button>
            <Button
              size="sm"
              type="submit"
              variant="primary"
              disabled={profile.pending || !draft.trim() || !dirty}
            >
              {t("common.save")}
            </Button>
          </div>
        )}
        {draft !== undefined && <ErrorState error={profile.error} />}
      </form>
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
            disabled={signOut.pending || profile.pending}
            onClick={signOut.run}
          >
            {t("nav.signOut")}
          </Button>
        </SettingRow>
        <ErrorState error={signOut.error} />
      </SettingsCard>
      <SettingsCard title={t("account.app")}>
        <InstallPreference />
        {spaceFilesEnabled && org && org.role !== "viewer" && (
          <PersonalStoragePreference org={org} />
        )}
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
  const queryKey = accountKey("notification-preferences", "preferences", {
    accountId: account,
  });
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

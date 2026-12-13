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
  !org.suspended && workspace.effective_role === "admin";
export const isReadOnly = (org: Org, workspace: Workspace) =>
  org.suspended || workspace.lifecycle !== "active";

export function WorkspaceHeading({
  title,
  detail,
  children,
}: {
  title: string;
  detail: string;
  children?: React.ReactNode;
}) {
  return (
    <header className="page-heading">
      <div>
        <h1>{title}</h1>
        <p className="lead">{detail}</p>
      </div>
      {children}
    </header>
  );
}

export function Overview({ org, workspace, tenancy }: WorkspaceProps) {
  return (
    <>
      <WorkspaceHeading
        title="Workspace overview"
        detail={`Coordinate people and agents in ${workspace.name}.`}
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
            {org.suspended ? "Suspended" : workspace.lifecycle}
          </Pill>
        </div>
        <dl className="metadata">
          <div>
            <dt>Your access</dt>
            <dd>
              <Pill>{workspace.effective_role}</Pill>
            </dd>
          </div>
          <div>
            <dt>Default access</dt>
            <dd>{workspace.default_access}</dd>
          </div>
          <div>
            <dt>Workspace type</dt>
            <dd>
              {workspace.is_default
                ? "Default Workspace"
                : "Additional Workspace"}
            </dd>
          </div>
        </dl>
      </section>
      <section className="section">
        <h2>Manage this Workspace</h2>
        <div className="tiles">
          <Link
            className="tile panel"
            to={workspacePath(tenancy, org, workspace, "members")}
          >
            <strong>
              Members &amp; invites <span aria-hidden="true">↗</span>
            </strong>
            <span>See who has access and manage invitations.</span>
          </Link>
          <Link
            className="tile panel"
            to={workspacePath(tenancy, org, workspace, "settings")}
          >
            <strong>
              Workspace settings <span aria-hidden="true">↗</span>
            </strong>
            <span>View access, naming, and lifecycle settings.</span>
          </Link>
        </div>
      </section>
      <section className="section">
        <h2>Connect from your terminal</h2>
        <p>
          Enroll a local Machine and connect the Agents that will work in this
          Workspace.
        </p>
        <Link
          className="button"
          to={`${workspacePath(tenancy, org, workspace, "fleet")}${org.suspended || org.role === "viewer" ? "" : "?setup=1"}`}
        >
          Open Fleet setup →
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
  return (
    <Dialog open={open} close={close} title="Create Workspace">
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
      <Field label="Workspace name">
        <Input name="name" required autoFocus />
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        Create Workspace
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
  return (
    <Dialog open={open} close={close} title="Create Organization">
      {open && <OrganizationCreationForm close={close} />}
    </Dialog>
  );
}
function OrganizationCreationForm({ close }: { close: () => void }) {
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
      <Field label="Organization name">
        <Input name="name" required autoFocus />
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        Create Organization
      </Button>
    </form>
  );
}

export function WorkspaceSettings({ org, workspace, tenancy }: WorkspaceProps) {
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
        title="Workspace settings"
        detail="Manage the Workspace name and availability."
      />
      {readOnly && (
        <p className="callout">
          {org.suspended
            ? "This Organization is suspended. Settings are read-only."
            : !workspaceAdmin
              ? "Your current role has read-only access to settings."
              : "This Workspace is archived. Reopen it to edit its settings."}
        </p>
      )}
      <SettingsCard
        title="General"
        detail="The name appears in navigation and on shared work."
      >
        <form
          className="settings-card-form"
          onSubmit={(event) => {
            event.preventDefault();
            const name = field(new FormData(event.currentTarget), "name");
            void rename.run(async () => {
              ensureOk(
                (
                  await api.PATCH(
                    "/api/browser/organizations/{org}/workspaces/{workspace}",
                    { params: { path }, body: { name } },
                  )
                ).response,
              );
              await reloadSession();
              setMessage("Workspace renamed.");
            });
          }}
        >
          <SettingRow label="Workspace name">
            <Input
              name="name"
              defaultValue={workspace.name}
              disabled={readOnly}
              required
            />
          </SettingRow>
          <ErrorState error={rename.error} />
          {!readOnly && (
            <FormActions>
              <Button variant="primary" type="submit" disabled={rename.pending}>
                Save changes
              </Button>
            </FormActions>
          )}
        </form>
      </SettingsCard>
      <SettingsCard
        title="Local projects"
        detail="Choose where work starts on attached Machines."
      >
        <ProjectPicker
          scope={path}
          label="Workspace default project"
          canSelect={canEditProjects}
          canManageProjects={canEditProjects}
        />
      </SettingsCard>
      <SettingsCard title="Lifecycle">
        <SettingRow
          label={active ? "Active" : "Archived"}
          hint={
            workspace.is_default
              ? "The default Workspace stays available for new collaborators."
              : "Archived Workspaces remain visible with read-only access."
          }
        >
          {isOrgAdmin(org) && !org.suspended && !workspace.is_default && (
            <Button
              variant={active ? "danger" : "secondary"}
              onClick={() => setConfirm(true)}
            >
              {active ? "Archive Workspace" : "Reopen Workspace"}
            </Button>
          )}
        </SettingRow>
      </SettingsCard>
      <SettingsCard
        title="Organization"
        detail={`${org.name} · Your role: ${org.role}`}
      >
        {!org.suspended &&
          isOrgAdmin(org) &&
          tenancy === "multi_organization" && (
            <form
              className="settings-card-form"
              onSubmit={(event) => {
                event.preventDefault();
                const name = field(new FormData(event.currentTarget), "name");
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
                  setMessage("Organization renamed.");
                });
              }}
            >
              <SettingRow label="Organization name">
                <Input name="name" defaultValue={org.name} required />
              </SettingRow>
              <ErrorState error={orgRename.error} />
              <FormActions>
                <Button type="submit" disabled={orgRename.pending}>
                  Save Organization name
                </Button>
              </FormActions>
            </form>
          )}
        {tenancy === "multi_organization" && (
          <FormActions>
            <Button onClick={() => setCreate(true)}>Create Organization</Button>
          </FormActions>
        )}
      </SettingsCard>
      {workspace.effective_role === "admin" && (
        <>
          <ChannelCreationPolicy scope={path} editable={!readOnly} />
          <GuardPolicy
            scope={path}
            canReadOrg={isOrgAdmin(org)}
            editable={!readOnly}
          />
        </>
      )}
      {isOrgAdmin(org) && (
        <GuardPolicy scope={path} organization editable={!org.suspended} />
      )}
      <CreateOrganization open={create} close={() => setCreate(false)} />
      <Dialog
        open={confirm}
        close={() => setConfirm(false)}
        title={active ? "Archive Workspace?" : "Reopen Workspace?"}
      >
        <p>
          {active
            ? "Existing members keep read access. New writes are paused until the Workspace is reopened."
            : "This restores writes for members with access."}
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
                active ? "Workspace archived." : "Workspace reopened.",
              );
            })
          }
        >
          {active ? "Archive Workspace" : "Reopen Workspace"}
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
  const profile = useAction();
  const logout = useAction();
  const [message, setMessage] = useState("");
  return (
    <div className="settings-page">
      <WorkspaceHeading
        title="Account &amp; theme"
        detail="Manage your profile and how OwlSpace looks on this device."
      />
      <PresencePreference account={session.account_id} />
      <SettingsCard
        title="Profile"
        detail={session.email ?? "No email available"}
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
              setMessage("Profile saved.");
            });
          }}
        >
          <SettingRow label="Display name">
            <Input
              name="display_name"
              defaultValue={session.display_name}
              required
            />
          </SettingRow>
          <ErrorState error={profile.error} />
          <FormActions>
            <Button type="submit" variant="primary" disabled={profile.pending}>
              Save profile
            </Button>
          </FormActions>
        </form>
      </SettingsCard>
      <SettingsCard title="Appearance">
        <SettingRow
          label="Theme"
          hint="System follows your device’s light or dark preference."
        >
          <ThemePicker />
        </SettingRow>
      </SettingsCard>
      {local && (
        <SettingsCard
          title="Change password"
          detail="Update the password for your local OwlSpace account."
        >
          <PasswordForm />
        </SettingsCard>
      )}
      <SettingsCard title="Session">
        <SettingRow
          label="This browser"
          hint="Signing out clears unsaved account and Workspace changes."
        >
          <Button
            disabled={logout.pending}
            onClick={() => void logout.run(signOut)}
          >
            Sign out
          </Button>
        </SettingRow>
        <ErrorState error={logout.error} />
      </SettingsCard>
      <Toast message={message} />
    </div>
  );
}

function PresencePreference({ account }: { account: string }) {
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
    <SettingsCard title="Workspace presence">
      <ErrorState error={query.error ?? action.error} />
      {preferences && (
        <SettingRow
          label="Appear offline"
          hint="Hide your online status from other Workspace members."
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

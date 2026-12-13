import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "react-router";
import { openDm, refreshDiscussions } from "../api/discussions";
import { workspacePath } from "../routes";
import {
  api,
  appUrl,
  ensureOk,
  reloadSession,
  required,
  type Schema,
} from "../api/session";
import {
  Avatar,
  Button,
  CodeBlock,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Select,
  Skeleton,
  Option,
  Combobox,
} from "../components/ui";
import { field, useAction } from "../components/ui/action";
import {
  canManageWorkspace,
  isOrgAdmin,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";

const roles = ["viewer", "member", "admin"] as const;
const roleChoices = roles.map((role) => (
  <Option key={role} value={role}>
    {role}
  </Option>
));
const readRole = (data: FormData): Schema<"WorkspaceRole"> => {
  const role = field(data, "role");
  if (role === "viewer" || role === "member" || role === "admin") return role;
  throw new Error("Select a valid role.");
};

export function Members({
  org,
  workspace,
  tenancy,
  session,
  local,
}: WorkspaceProps & { session: Schema<"SessionContext">; local: boolean }) {
  const path = { org: org.organization_id, workspace: workspace.workspace_id };
  const navigate = useNavigate();
  const dm = useAction();
  const organizationAdmin = isOrgAdmin(org);
  const workspaceAdmin = workspace.effective_role === "admin";
  const readOnly = isReadOnly(org, workspace);
  const allowWorkspace = canManageWorkspace(org, workspace) && !readOnly;
  const allowOrganization = organizationAdmin && !org.suspended;
  const [scope, setScope] = useState<"workspace" | "organization">("workspace");
  return (
    <>
      <WorkspaceHeading
        title="Members &amp; invites"
        detail={`Review access to ${workspace.name} and invite collaborators.`}
      />
      {(readOnly || workspace.effective_role === "viewer") && (
        <p className="callout">
          {org.suspended
            ? "This Organization is suspended. Membership changes are paused."
            : workspace.lifecycle !== "active"
              ? "This Workspace is archived. Its memberships are read-only."
              : "Your Workspace access is read-only."}
        </p>
      )}
      {organizationAdmin && (
        <div className="segmented" role="group" aria-label="Membership scope">
          <Button
            variant="quiet"
            aria-pressed={scope === "workspace"}
            onClick={() => setScope("workspace")}
          >
            Workspace
          </Button>
          <Button
            variant="quiet"
            aria-pressed={scope === "organization"}
            onClick={() => setScope("organization")}
          >
            Organization
          </Button>
        </div>
      )}
      {scope === "workspace" || !organizationAdmin ? (
        <>
          <WorkspaceMembers
            path={path}
            viewAdmin={workspaceAdmin}
            editable={allowWorkspace}
            canListOrg={organizationAdmin}
            self={session.account_id}
            startDm={
              readOnly
                ? undefined
                : (id) =>
                    void dm.run(async () => {
                      const discussion = await openDm(path, "human", id);
                      void refreshDiscussions(path);
                      navigate(
                        `${workspacePath(tenancy, org, workspace, "dms")}/${discussion.id}`,
                      );
                    })
            }
            dmPending={dm.pending}
          />
          <ErrorState error={dm.error} />
          {workspaceAdmin && (
            <Invites
              key="workspace"
              path={path}
              scope="workspace"
              editable={allowWorkspace}
            />
          )}
        </>
      ) : (
        <>
          <OrgMembers
            path={path}
            editable={allowOrganization}
            self={session.account_id}
            canReset={
              local &&
              org.role === "owner" &&
              tenancy === "single_organization" &&
              allowOrganization
            }
          />
          <Invites
            key="organization"
            path={path}
            scope="organization"
            editable={allowOrganization}
          />
        </>
      )}
    </>
  );
}

type ScopePath = { org: string; workspace: string };
function Person({ name, role }: { name: string; role?: string | undefined }) {
  return (
    <div className="row">
      <Avatar name={name} />
      <strong>{name}</strong>
      {role && <Pill>{role}</Pill>}
    </div>
  );
}

function useOrgMembers(path: ScopePath, enabled = true) {
  return useQuery({
    queryKey: ["org-members", path.org],
    enabled,
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/members", {
          params: { path: { org: path.org } },
          signal,
        }),
      ),
  });
}

function WorkspaceMembers({
  path,
  viewAdmin,
  editable,
  canListOrg,
  self,
  startDm,
  dmPending,
}: {
  path: ScopePath;
  viewAdmin: boolean;
  editable: boolean;
  canListOrg: boolean;
  self: string;
  startDm: ((_id: string) => void) | undefined;
  dmPending: boolean;
}) {
  const client = useQueryClient();
  const key = ["workspace-members", path];
  const query = useQuery({
    queryKey: key,
    enabled: viewAdmin,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/memberships",
          { params: { path }, signal },
        ),
      ),
  });
  const roster = useQuery({
    queryKey: ["roster", path],
    queryFn: async ({ signal }) => {
      const result: Schema<"WorkspaceHuman">[] = [];
      let cursor: string | undefined;
      do {
        const page: Schema<"WorkspaceHumanRoster"> = required(
          await api.GET(
            "/api/browser/organizations/{org}/workspaces/{workspace}/members",
            { params: { path, query: cursor ? { cursor } : {} }, signal },
          ),
        );
        result.push(...page.members);
        cursor = page.next_cursor ?? undefined;
      } while (cursor);
      return result;
    },
  });
  const orgMembers = useOrgMembers(path, canListOrg && editable);
  const action = useAction();
  const [target, setTarget] = useState<{
    account_id: string;
    display_name: string;
    role?: Schema<"WorkspaceRole">;
  } | null>(null);
  const existing = new Set(query.data?.map((person) => person.account_id));
  const candidates = (orgMembers.data ?? roster.data ?? []).filter(
    (person) => !existing.has(person.account_id) && person.account_id !== self,
  );
  const displayed = [
    ...(query.data ?? []),
    ...(roster.data ?? []).filter((person) => !existing.has(person.account_id)),
  ];
  const finish = async () => {
    setTarget(null);
    await Promise.all([
      client.invalidateQueries({ queryKey: key }),
      client.invalidateQueries({ queryKey: ["roster", path] }),
      reloadSession(),
    ]);
  };
  const set = (account: string, role: Schema<"WorkspaceRole">) =>
    action.run(async () => {
      ensureOk(
        (
          await api.PUT(
            "/api/browser/organizations/{org}/workspaces/{workspace}/memberships/{account}",
            { params: { path: { ...path, account } }, body: { role } },
          )
        ).response,
      );
      await finish();
    });
  return (
    <section className="section">
      <h2>Workspace members</h2>
      <p>
        {viewAdmin
          ? "Manage explicit Workspace membership grants. Other collaborators may enter through Organization access."
          : "People with access to this Workspace."}
      </p>
      {(query.isFetching || roster.isFetching) && !displayed.length && (
        <Skeleton />
      )}
      <ErrorState
        error={query.error ?? roster.error}
        again={() => {
          if (viewAdmin) void query.refetch();
          void roster.refetch();
        }}
      />
      {displayed.length > 0 ? (
        <ul className="people">
          {displayed.map((person) => (
            <li key={person.account_id} className="row spread">
              <Person
                name={person.display_name}
                role={"role" in person ? person.role : undefined}
              />
              <div className="row collab-wrap">
                {startDm &&
                  person.account_id !== self &&
                  (roster.data?.some(
                    (member) => member.account_id === person.account_id,
                  ) ??
                    false) && (
                    <Button
                      variant="quiet"
                      disabled={dmPending}
                      onClick={() => startDm(person.account_id)}
                      aria-label={`Message ${person.display_name}`}
                    >
                      Message
                    </Button>
                  )}
                {editable && person.account_id !== self && "role" in person && (
                  <Button variant="quiet" onClick={() => setTarget(person)}>
                    Edit role
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
      ) : (
        !query.isFetching &&
        !roster.isFetching && (
          <EmptyState
            title="No explicit Workspace memberships"
            detail="Workspace access can also be inherited from the Organization."
          />
        )
      )}
      {editable && candidates.length > 0 && (
        <form
          className="inline-form"
          onSubmit={(event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            void set(field(data, "account"), readRole(data));
          }}
        >
          <Field label="Organization member">
            <Combobox name="account" required>
              <Option value="">Choose a member</Option>
              {candidates.map((person) => (
                <Option key={person.account_id} value={person.account_id}>
                  {person.display_name}
                </Option>
              ))}
            </Combobox>
          </Field>
          <Field label="Workspace role">
            <Select name="role">{roleChoices}</Select>
          </Field>
          <Button type="submit" disabled={action.pending}>
            Add Workspace access
          </Button>
        </form>
      )}
      {!target && <ErrorState error={action.error} />}
      <Dialog
        open={target !== null}
        close={() => setTarget(null)}
        title="Edit Workspace access"
      >
        {target && (
          <form
            className="stack"
            onSubmit={(event) => {
              event.preventDefault();
              void set(
                target.account_id,
                readRole(new FormData(event.currentTarget)),
              );
            }}
          >
            <p>{target.display_name}</p>
            <Field label="Workspace role">
              <Select name="role" defaultValue={target.role}>
                {roleChoices}
              </Select>
            </Field>
            <ErrorState error={action.error} />
            <div className="row">
              <Button variant="primary" type="submit" disabled={action.pending}>
                Save role
              </Button>
              <Button
                variant="danger"
                disabled={action.pending}
                onClick={() =>
                  void action.run(async () => {
                    ensureOk(
                      (
                        await api.DELETE(
                          "/api/browser/organizations/{org}/workspaces/{workspace}/memberships/{account}",
                          {
                            params: {
                              path: { ...path, account: target.account_id },
                            },
                          },
                        )
                      ).response,
                    );
                    await finish();
                  })
                }
              >
                Remove Workspace access
              </Button>
            </div>
          </form>
        )}
      </Dialog>
    </section>
  );
}

function OrgMembers({
  path,
  editable,
  self,
  canReset,
}: {
  path: ScopePath;
  editable: boolean;
  self: string;
  canReset: boolean;
}) {
  const members = useOrgMembers(path);
  const [reset, setReset] = useState<Schema<"OrgMembership"> | null>(null);
  const [url, setUrl] = useState("");
  const action = useAction();
  return (
    <section className="section">
      <h2>Organization members</h2>
      <p>Organization roles apply across all Workspaces.</p>
      {members.isPending && <Skeleton />}
      <ErrorState error={members.error} again={() => void members.refetch()} />
      <ul className="people">
        {members.data?.map((person) => (
          <li key={person.account_id} className="row spread">
            <Person name={person.display_name} role={person.role} />
            {editable && canReset && person.account_id !== self && (
              <Button
                variant="quiet"
                onClick={() => {
                  setUrl("");
                  setReset(person);
                }}
              >
                Issue password reset
              </Button>
            )}
          </li>
        ))}
      </ul>
      <Dialog
        open={reset !== null}
        close={() => {
          setReset(null);
          setUrl("");
        }}
        title="Issue password reset"
      >
        {reset &&
          (url ? (
            <>
              <p>Copy this one-time link now. It expires in 10 minutes.</p>
              <CodeBlock code={url} />
            </>
          ) : (
            <form
              className="stack"
              onSubmit={(event) => {
                event.preventDefault();
                const form = event.currentTarget;
                const password = field(new FormData(form), "password");
                form.reset();
                void action.run(async () => {
                  ensureOk(
                    (
                      await api.POST("/api/browser/auth/confirm-password", {
                        body: { password },
                      })
                    ).response,
                  );
                  const result = required(
                    await api.POST(
                      "/api/browser/accounts/{account}/password-reset",
                      { params: { path: { account: reset.account_id } } },
                    ),
                  );
                  setUrl(new URL(result.reset_path, location.origin).href);
                });
              }}
            >
              <p>
                Confirm your password to issue a one-time link for{" "}
                {reset.display_name}. Only accounts with a local password can
                use this link.
              </p>
              <Field label="Your password">
                <Input
                  name="password"
                  type="password"
                  autoComplete="current-password"
                  required
                />
              </Field>
              <ErrorState error={action.error} />
              <Button variant="primary" type="submit" disabled={action.pending}>
                Create password reset link
              </Button>
            </form>
          ))}
      </Dialog>
    </section>
  );
}

function Invites({
  path,
  scope,
  editable,
}: {
  path: ScopePath;
  scope: "organization" | "workspace";
  editable: boolean;
}) {
  const action = useAction();
  const [url, setUrl] = useState("");
  const [create, setCreate] = useState(false);
  const orgOnly = scope === "organization";
  const invites = useQuery({
    queryKey: ["invites", scope, path],
    queryFn: async ({ signal }) =>
      required(
        await (orgOnly
          ? api.GET("/api/browser/organizations/{org}/invites", {
              params: { path },
              signal,
            })
          : api.GET(
              "/api/browser/organizations/{org}/workspaces/{workspace}/invites",
              { params: { path }, signal },
            )),
      ),
  });
  return (
    <section className="section">
      <div className="row spread">
        <h2>Invitation links</h2>
        {editable && (
          <Button
            variant="primary"
            onClick={() => {
              setUrl("");
              setCreate(true);
            }}
          >
            Create invitation
          </Button>
        )}
      </div>
      <p>Share one-time links with the people you want to invite.</p>
      {invites.isPending && <Skeleton />}
      <ErrorState error={invites.error} again={() => void invites.refetch()} />
      {invites.data?.length === 0 && (
        <EmptyState
          title="No invitation links"
          detail="New invitations appear here until they expire, are used, or are revoked."
        />
      )}
      {invites.data && invites.data.length > 0 && (
        <ul className="people">
          {invites.data.map((invite) => (
            <li className="row spread" key={invite.invite_id}>
              <div className="row">
                <Pill>{invite.role}</Pill>
                <small>
                  {invite.uses_count} / {invite.max_uses ?? "unlimited"} used
                </small>
                {invite.expires_at && (
                  <small>
                    Expires {new Date(invite.expires_at).toLocaleDateString()}
                  </small>
                )}
              </div>
              {editable && (
                <Button
                  variant="quiet"
                  disabled={action.pending}
                  onClick={() =>
                    void action.run(async () => {
                      const target = { ...path, invite: invite.invite_id };
                      ensureOk(
                        (
                          await (orgOnly
                            ? api.DELETE(
                                "/api/browser/organizations/{org}/invites/{invite}",
                                { params: { path: target } },
                              )
                            : api.DELETE(
                                "/api/browser/organizations/{org}/workspaces/{workspace}/invites/{invite}",
                                { params: { path: target } },
                              ))
                        ).response,
                      );
                      await invites.refetch();
                    })
                  }
                >
                  Revoke
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
      {!create && <ErrorState error={action.error} />}
      <Dialog
        open={create}
        close={() => {
          setCreate(false);
          setUrl("");
        }}
        title="Create one-time invitation"
      >
        {url ? (
          <>
            <p>
              Copy the link now. OwlSpace will not show it again after you close
              this dialog.
            </p>
            <CodeBlock code={url} />
          </>
        ) : (
          <form
            className="stack"
            onSubmit={(event) => {
              event.preventDefault();
              const role = readRole(new FormData(event.currentTarget));
              void action.run(async () => {
                const body = {
                  role,
                  max_uses: 1,
                  expires_at: new Date(Date.now() + 7 * 86400000).toISOString(),
                };
                const issued = required(
                  await (orgOnly
                    ? api.POST("/api/browser/organizations/{org}/invites", {
                        params: { path },
                        body,
                      })
                    : api.POST(
                        "/api/browser/organizations/{org}/workspaces/{workspace}/invites",
                        { params: { path }, body },
                      )),
                );
                if (!issued.token)
                  throw new Error(
                    "The invitation exists, but its one-time token is unavailable.",
                  );
                setUrl(appUrl(`/invite/${issued.token}`));
                await invites.refetch();
              });
            }}
          >
            <Field label="Invitation role">
              <Select name="role" defaultValue="member">
                {roleChoices}
              </Select>
            </Field>
            <p>The link can be used once and expires in seven days.</p>
            <ErrorState error={action.error} />
            <Button type="submit" variant="primary" disabled={action.pending}>
              Create invitation link
            </Button>
          </form>
        )}
      </Dialog>
    </section>
  );
}

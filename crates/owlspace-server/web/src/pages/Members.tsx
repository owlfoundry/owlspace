import { orgKey, workspaceKey } from "../api/query-keys.ts";
import { organizationUsageOptions } from "../api/files";
import { OrganizationLimitAction } from "../components/ui/Surface";
import { workspaceRoleFallback } from "../api/membership-fallback";
import { ActionMenu } from "../components/ui/ActionMenu";
import { SegmentedControl } from "../components/ui";
import { ValidationError } from "../i18n/validation-error.ts";
import { formatDate } from "../i18n/locale";
import { useLayoutEffect, useRef, useState } from "react";
import { useLocale, type Translate } from "../i18n/provider";
import { roleLabels } from "../i18n/labels";
import {
  authorized,
  ConfirmAction,
  OperationForm,
} from "../components/ui/Operations";
import {
  useInfiniteQuery,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useLocation, useNavigate, useSearchParams } from "react-router";
import {
  openDm,
  refreshDiscussions,
  setDmVisibility,
} from "../api/discussions";
import { workspacePath } from "../routes";
import { accessLost, readable } from "../api/workspace";
import { workspaceCandidates } from "../api/runtime-authority";
import {
  api,
  appUrl,
  apiErrorCode,
  checkApiResult,
  ensureOk,
  sessionProof,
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
const roleChoices = (t: Translate) =>
  roles.map((role) => (
    <Option key={role} value={role}>
      {t(roleLabels[role])}
    </Option>
  ));
const readRole = (data: FormData): Schema<"WorkspaceRole"> => {
  const role = field(data, "role");
  if (role === "viewer" || role === "member" || role === "admin") return role;
  throw new ValidationError("validation.role");
};

export function Members({
  org,
  workspace,
  tenancy,
  session,
}: WorkspaceProps & { session: Schema<"SessionContext"> }) {
  const { t } = useLocale();
  const path = { org: org.organization_id, workspace: workspace.workspace_id };
  const navigate = useNavigate();
  const dm = useAction();
  const where = useLocation();
  const currentRoute = useRef<symbol | null>(null);
  useLayoutEffect(() => {
    currentRoute.current = Symbol();
    return () => {
      currentRoute.current = null;
    };
  }, [where.key, path.org, path.workspace, session.account_id]);
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") === "invites" ? "invites" : "members";
  const setTab = (page: "members" | "invites") =>
    setParams(page === "invites" ? { tab: page } : {}, { state: where.state });
  const organizationAdmin = isOrgAdmin(org);
  const workspaceAdmin = workspace.effective_role === "admin";
  const readOnly = isReadOnly(org, workspace);
  const allowWorkspace = canManageWorkspace(org, workspace) && !readOnly;
  return (
    <>
      <WorkspaceHeading title={t("settings.members")} />
      {workspaceAdmin && (
        <SegmentedControl
          label={t("settings.members")}
          value={tab}
          onChange={setTab}
          options={[
            { value: "members", label: t("members.tabMembers") },
            { value: "invites", label: t("members.tabInvites") },
          ]}
        />
      )}
      {!readOnly && workspace.effective_role === "viewer" && (
        <p className="callout">{t("members.yourWorkspaceAccessIsReadOnly")}</p>
      )}
      {(!workspaceAdmin || tab === "members") && (
        <WorkspaceMembers
          path={path}
          viewAdmin={workspaceAdmin}
          editable={allowWorkspace}
          revocable={workspaceAdmin && workspace.lifecycle !== "deleted"}
          canListOrg={organizationAdmin}
          defaultAccess={workspace.default_access}
          goToInvites={() => setTab("invites")}
          self={session.account_id}
          startDm={
            readOnly
              ? undefined
              : (id) =>
                  void dm.run(async () => {
                    const route = currentRoute.current;
                    const proof = sessionProof(session.account_id, path);
                    const discussion = await openDm(path, "human", id, proof());
                    if (!route || currentRoute.current !== route) return;
                    await setDmVisibility(
                      { ...path, channel: discussion.id },
                      session.account_id,
                      { hidden: false },
                    );
                    if (currentRoute.current !== route) return;
                    void refreshDiscussions(path);
                    navigate(
                      `${workspacePath(tenancy, org, workspace, "dms")}/${discussion.id}`,
                    );
                  })
          }
          dmPending={dm.pending}
        />
      )}
      <ErrorState error={dm.error} />
      {workspaceAdmin && tab === "invites" && (
        <Invites
          key="workspace"
          path={path}
          scope="workspace"
          canReadUsage={organizationAdmin}
          editable={allowWorkspace}
          revocable={!org.suspended && workspace.lifecycle !== "deleted"}
        />
      )}
    </>
  );
}

export function OrganizationMemberships({
  org,
  tenancy,
  session,
  passwordReset,
}: Pick<WorkspaceProps, "org" | "tenancy"> & {
  session: Schema<"SessionContext">;
  passwordReset: boolean;
}) {
  const { t } = useLocale();
  if (!isOrgAdmin(org)) return null;
  const path = { org: org.organization_id };
  return (
    <>
      <WorkspaceHeading title={t("settings.members")} />
      <OrgMembers
        path={path}
        editable={!org.suspended}
        owner={org.role === "owner"}
        manageAccountAccess={
          org.role === "owner" && tenancy === "single_organization"
        }
        self={session.account_id}
        canReset={
          passwordReset &&
          org.role === "owner" &&
          tenancy === "single_organization"
        }
      />
      <Invites
        path={path}
        scope="organization"
        canReadUsage
        editable={!org.suspended}
      />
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

function useOrgMembers(path: { org: string }, enabled = true) {
  return useQuery({
    queryKey: orgKey(path.org, "org-members", "list"),
    meta: { clearOnAccessLoss: true },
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
  revocable,
  canListOrg,
  defaultAccess,
  goToInvites,
  self,
  startDm,
  dmPending,
}: {
  path: ScopePath;
  viewAdmin: boolean;
  editable: boolean;
  revocable: boolean;
  canListOrg: boolean;
  defaultAccess: Schema<"DefaultAccess">;
  goToInvites: () => void;
  self: string;
  startDm: ((_id: string) => void) | undefined;
  dmPending: boolean;
}) {
  const { t } = useLocale();
  const client = useQueryClient();
  const key = workspaceKey(path, "workspace-members", "list");
  const query = useQuery({
    queryKey: key,
    meta: { clearOnAccessLoss: true },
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
    queryKey: workspaceKey(path, "workspace-roster", "list"),
    meta: { clearOnAccessLoss: true },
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
  const orgMembers = useOrgMembers(path, canListOrg && (editable || revocable));
  const action = useAction();
  const [target, setTarget] = useState<{
    account_id: string;
    display_name: string;
    role?: Schema<"WorkspaceRole">;
  } | null>(null);
  const [removing, setRemoving] = useState(false);
  const fallback = target?.role
    ? workspaceRoleFallback(
        defaultAccess,
        target.role,
        readable(orgMembers)?.find(
          ({ account_id }) => account_id === target.account_id,
        )?.role,
      )
    : null;
  const explicit = viewAdmin ? readable(query) : undefined;
  const people = readable(roster);
  const existing = new Set(explicit?.map((person) => person.account_id));
  const candidates = workspaceCandidates<
    Pick<Schema<"WorkspaceHuman">, "account_id" | "display_name">
  >(
    canListOrg && editable,
    canListOrg && editable ? readable(orgMembers) : undefined,
    people,
    existing,
    self,
  );
  const displayed = [
    ...(explicit ?? []),
    ...(people ?? []).filter((person) => !existing.has(person.account_id)),
  ];
  const closeRoleDialog = () => {
    setTarget(null);
    setRemoving(false);
  };
  const finish = async () => {
    closeRoleDialog();
    await Promise.all([
      client.invalidateQueries({ queryKey: key }),
      client.invalidateQueries({
        queryKey: workspaceKey(path, "workspace-roster", "list"),
      }),
      reloadSession(),
    ]);
  };
  const set = (account: string, role: Schema<"WorkspaceRole">) =>
    action.run(async () => {
      checkApiResult(
        await api.PUT(
          "/api/browser/organizations/{org}/workspaces/{workspace}/memberships/{account}",
          { params: { path: { ...path, account } }, body: { role } },
        ),
      );
      await finish();
    });
  return (
    <section
      className="member-section"
      aria-label={t("members.workspaceMembers")}
    >
      <p>
        {viewAdmin
          ? t(
              "members.manageExplicitWorkspaceMembershipGrantsOtherCollaborators",
            )
          : t("members.peopleWithAccessToThisWorkspace")}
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
        <ul className="people collection-list">
          {displayed.map((person) => (
            <li key={person.account_id} className="row spread member-row">
              <div className="row">
                <Person
                  name={person.display_name}
                  role={
                    "role" in person ? t(roleLabels[person.role]) : undefined
                  }
                />
                <small className="muted">
                  {t(
                    "role" in person
                      ? "members.explicitGrant"
                      : "members.inheritedAccess",
                  )}
                </small>
              </div>
              <div className="row collab-wrap">
                {startDm &&
                  person.account_id !== self &&
                  (people?.some(
                    (member) => member.account_id === person.account_id,
                  ) ??
                    false) && (
                    <Button
                      variant="quiet"
                      disabled={dmPending}
                      onClick={() => startDm(person.account_id)}
                      aria-label={t("members.messageNamed", {
                        name: person.display_name,
                      })}
                    >
                      {t("chat.message")}
                    </Button>
                  )}
                {(editable || revocable) &&
                  person.account_id !== self &&
                  "role" in person && (
                    <ActionMenu label={t("common.moreActions")}>
                      {editable && (
                        <Button
                          variant="quiet"
                          onClick={() => {
                            setRemoving(false);
                            setTarget(person);
                          }}
                        >
                          {t("members.editRole")}
                        </Button>
                      )}
                      {revocable && (
                        <Button
                          variant="quiet-danger"
                          onClick={() => {
                            setRemoving(true);
                            setTarget(person);
                          }}
                        >
                          {t("members.removeExplicitRole")}
                        </Button>
                      )}
                    </ActionMenu>
                  )}
              </div>
            </li>
          ))}
        </ul>
      ) : (
        !query.isFetching &&
        !roster.isFetching && (
          <EmptyState
            variant="section"
            title={t("members.noExplicitWorkspaceMemberships")}
            detail={t("members.workspaceAccessCanAlsoBeInheritedFrom")}
          />
        )
      )}
      {editable && explicit !== undefined && candidates.length > 0 && (
        <form
          className="inline-form"
          onSubmit={(event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            void set(field(data, "account"), readRole(data));
          }}
        >
          <Field
            label={t(
              canListOrg
                ? "members.organizationMember"
                : "members.workspaceMembers",
            )}
          >
            <Combobox name="account" required>
              <Option value="">{t("members.chooseAMember")}</Option>
              {candidates.map((person) => (
                <Option key={person.account_id} value={person.account_id}>
                  {person.display_name}
                </Option>
              ))}
            </Combobox>
          </Field>
          <Field label={t("members.workspaceRole")}>
            <Select name="role">{roleChoices(t)}</Select>
          </Field>
          <Button type="submit" disabled={action.pending}>
            {t("members.addWorkspaceAccess")}
          </Button>
        </form>
      )}
      {editable && !canListOrg && explicit !== undefined && (
        <div className="row collab-wrap">
          <small className="muted">
            {t("members.workspaceCandidatesOnly")}
          </small>
          <Button variant="quiet" onClick={goToInvites}>
            {t("members.invitationLinks")}
          </Button>
        </div>
      )}
      {!target && <ErrorState error={action.error} quotaOrg={path.org} />}
      <Dialog
        open={
          (removing ? revocable : editable) &&
          !accessLost(query.error) &&
          target !== null
        }
        close={closeRoleDialog}
        title={t(
          removing
            ? "members.removeExplicitRole"
            : "members.editWorkspaceAccess",
        )}
        dismissible={!action.pending}
      >
        {target && removing && fallback ? (
          <div className="stack">
            <strong>{target.display_name}</strong>
            <p>
              {fallback.effective === "unknown"
                ? t("members.inheritedOrgAccessUnknown")
                : t("members.fallbackAccess", {
                    access: t(`members.fallback.${fallback.effective}`),
                  })}
            </p>
            {fallback.increasesAccess && (
              <p className="callout" role="alert">
                <strong>{t("members.roleIncreaseWarning")}</strong>
              </p>
            )}
            <ErrorState error={action.error} />
            <div className="row">
              <Button disabled={action.pending} onClick={closeRoleDialog}>
                {t("common.cancel")}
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
                {t("members.removeExplicitRole")}
              </Button>
            </div>
          </div>
        ) : (
          target &&
          editable && (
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
              <Field label={t("members.workspaceRole")}>
                <Select name="role" defaultValue={target.role}>
                  {roleChoices(t)}
                </Select>
              </Field>
              <ErrorState error={action.error} quotaOrg={path.org} />
              <div className="row">
                <Button
                  variant="primary"
                  type="submit"
                  disabled={action.pending}
                >
                  {t("members.saveRole")}
                </Button>
              </div>
            </form>
          )
        )}
      </Dialog>
    </section>
  );
}

type AccountAccessChange = {
  account: Schema<"AccountSummary">;
  kind: "disable" | "restore" | "revoke-sessions";
};

const accountActionPaths = {
  disable: "/api/browser/accounts/{account}/disable",
  restore: "/api/browser/accounts/{account}/restore",
  "revoke-sessions": "/api/browser/accounts/{account}/revoke-sessions",
} as const;

const accountActionLabels = {
  disable: ["members.suspendAccount", "members.suspendAccountDetail"],
  restore: ["members.restoreAccount", "members.restoreAccountDetail"],
  "revoke-sessions": ["members.revokeSessions", "members.revokeSessionsDetail"],
} as const;

function AccountIdentifier({ id }: { id: string }) {
  const { t } = useLocale();
  return (
    <span className="account-identifier">
      {t("members.accountId")}: <code dir="ltr">{id}</code>
    </span>
  );
}

function useAccountDirectory(
  org: string,
  status: Schema<"AccountStatus">,
  enabled: boolean,
) {
  return useInfiniteQuery({
    queryKey: orgKey(org, "account-directory", "list", { status }),
    meta: { clearOnAccessLoss: true },
    enabled,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET("/api/browser/accounts", {
          params: {
            query: { status, ...(pageParam && { cursor: pageParam }) },
          },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
}

function MoreAccounts({
  query,
}: {
  query: ReturnType<typeof useAccountDirectory>;
}) {
  const { t } = useLocale();
  return query.hasNextPage && !accessLost(query.error) ? (
    <div className="row">
      <Button
        disabled={query.isFetching}
        onClick={() => void query.fetchNextPage()}
      >
        {t("members.moreAccounts")}
      </Button>
    </div>
  ) : null;
}

function OrgMembers({
  path,
  editable,
  self,
  canReset,
  owner,
  manageAccountAccess,
}: {
  path: { org: string };
  editable: boolean;
  self: string;
  canReset: boolean;
  owner: boolean;
  manageAccountAccess: boolean;
}) {
  const { t } = useLocale();
  const [edit, setEdit] = useState<Schema<"OrgMembership"> | null>(null);
  const [remove, setRemove] = useState<Schema<"OrgMembership"> | null>(null);
  const [create, setCreate] = useState(false);
  const members = useOrgMembers(path, !manageAccountAccess);
  const active = useAccountDirectory(path.org, "active", manageAccountAccess);
  const disabled = useAccountDirectory(
    path.org,
    "disabled",
    manageAccountAccess,
  );
  const [accountChange, setAccountChange] = useState<AccountAccessChange>();
  const query = manageAccountAccess ? active : members;
  const denied = accessLost(query.error);
  const rows: (Schema<"OrgMembership"> | Schema<"AccountSummary">)[] =
    manageAccountAccess
      ? (readable(active)?.pages.flatMap((page) => page.items) ?? [])
      : (readable(members) ?? []);
  const suspended = readable(disabled)?.pages.flatMap((page) => page.items);
  const client = useQueryClient();
  async function refreshMembers() {
    await Promise.all([
      client.invalidateQueries({
        queryKey: orgKey(path.org, "org-members", "list"),
      }),
      client.invalidateQueries({
        queryKey: orgKey(path.org, "account-directory", "list"),
      }),
    ]);
  }
  const [reset, setReset] = useState<Schema<"OrgMembership"> | null>(null);
  const [url, setUrl] = useState("");
  const action = useAction();
  return (
    <>
      <section
        className="member-section"
        aria-label={t(
          manageAccountAccess ? "members.activeAccounts" : "org.members",
        )}
      >
        {(manageAccountAccess || (editable && canReset && !denied)) && (
          <div className="row spread member-section-heading">
            {manageAccountAccess && <h2>{t("members.activeAccounts")}</h2>}
            {editable && canReset && !denied && (
              <Button variant="primary" onClick={() => setCreate(true)}>
                {t("members.createLocalAccount")}
              </Button>
            )}
          </div>
        )}
        {query.isPending && <Skeleton />}
        <ErrorState error={query.error} again={() => void query.refetch()} />
        <ul className="people collection-list">
          {rows.map((person) => (
            <li key={person.account_id} className="row spread member-row">
              <div className="member-identity">
                <Person
                  name={person.display_name}
                  role={t(roleLabels[person.role])}
                />
                {manageAccountAccess && (
                  <AccountIdentifier id={person.account_id} />
                )}
              </div>
              <div className="row operation-wrap">
                {manageAccountAccess && "revision" in person && (
                  <Button
                    variant="quiet"
                    onClick={() =>
                      setAccountChange({
                        account: person,
                        kind: "revoke-sessions",
                      })
                    }
                  >
                    {t("members.revokeSessions")}
                  </Button>
                )}
                {manageAccountAccess && "revision" in person && (
                  <Button
                    variant="quiet-danger"
                    onClick={() =>
                      setAccountChange({ account: person, kind: "disable" })
                    }
                  >
                    {t("members.suspendAccount")}
                  </Button>
                )}
                {editable &&
                  person.account_id !== self &&
                  (owner ||
                    person.role === "member" ||
                    person.role === "viewer") && (
                    <ActionMenu label={t("common.moreActions")}>
                      <Button variant="quiet" onClick={() => setEdit(person)}>
                        {t("org.changeRole")}
                      </Button>
                      <Button
                        variant="quiet-danger"
                        onClick={() => setRemove(person)}
                      >
                        {t("members.removeOrganizationMember")}
                      </Button>
                    </ActionMenu>
                  )}
                {editable && canReset && person.account_id !== self && (
                  <Button
                    variant="quiet"
                    onClick={() => {
                      setUrl("");
                      setReset(person);
                    }}
                  >
                    {t("members.issuePasswordReset")}
                  </Button>
                )}
              </div>
            </li>
          ))}
        </ul>
        {manageAccountAccess && <MoreAccounts query={active} />}
        {editable && !denied && remove && (
          <ConfirmAction
            title={t("members.removeOrganizationMember")}
            label={t("members.removeOrganizationMember")}
            detail={t(
              remove.role === "viewer"
                ? "members.removeOrganizationMemberDetail"
                : "members.removeOrganizationMemberPersonalDetail",
              { name: remove.display_name },
            )}
            close={() => setRemove(null)}
            perform={async () => {
              ensureOk(
                (
                  await api.DELETE(
                    "/api/browser/organizations/{org}/members/{account}",
                    {
                      params: {
                        path: { org: path.org, account: remove.account_id },
                      },
                    },
                  )
                ).response,
              );
              await refreshMembers();
            }}
          />
        )}
        {editable && canReset && !denied && create && (
          <CreateLocalAccount
            close={() => setCreate(false)}
            refresh={refreshMembers}
          />
        )}
        {editable && !denied && edit && (
          <EditOrgMemberRoleDialog
            key={edit.account_id}
            org={path.org}
            member={edit}
            owner={owner}
            close={() => setEdit(null)}
            refresh={refreshMembers}
          />
        )}
        <Dialog
          open={canReset && !denied && reset !== null}
          close={() => {
            setReset(null);
            setUrl("");
          }}
          title={t("members.issuePasswordReset")}
        >
          {reset &&
            (url ? (
              <>
                <p>{t("members.copyThisOneTimeLinkNowIt")}</p>
                <CodeBlock code={url} />
              </>
            ) : (
              <form
                className="stack"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (action.pending) return;
                  void action.run(async () => {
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
                <p>{t("members.confirmReset", { name: reset.display_name })}</p>
                <ErrorState error={action.error} />
                <Button
                  variant="primary"
                  type="submit"
                  disabled={action.pending}
                >
                  {t("members.createPasswordResetLink")}
                </Button>
              </form>
            ))}
        </Dialog>
      </section>
      {manageAccountAccess && !denied && (
        <section
          className="member-section suspended-accounts"
          aria-label={t("members.suspendedAccounts")}
        >
          <h2>{t("members.suspendedAccounts")}</h2>
          <p>{t("members.suspendedAccountsHint")}</p>
          {disabled.isPending && <Skeleton />}
          <ErrorState
            error={disabled.error}
            again={() => void disabled.refetch()}
          />
          {suspended?.length === 0 && !disabled.error && (
            <p>{t("members.noSuspendedAccounts")}</p>
          )}
          {!!suspended?.length && (
            <ul className="people collection-list">
              {suspended.map((person) => (
                <li key={person.account_id} className="row spread member-row">
                  <div className="member-identity">
                    <Person
                      name={person.display_name}
                      role={t(roleLabels[person.role])}
                    />
                    <AccountIdentifier id={person.account_id} />
                  </div>
                  <Button
                    variant="quiet"
                    onClick={() =>
                      setAccountChange({ account: person, kind: "restore" })
                    }
                  >
                    {t("members.restoreAccount")}
                  </Button>
                </li>
              ))}
            </ul>
          )}
          <MoreAccounts query={disabled} />
        </section>
      )}
      {manageAccountAccess && !denied && accountChange && (
        <ConfirmAction
          title={t(accountActionLabels[accountChange.kind][0])}
          label={t(accountActionLabels[accountChange.kind][0])}
          detail={
            <>
              {t(accountActionLabels[accountChange.kind][1], {
                name: accountChange.account.display_name,
              })}
              <AccountIdentifier id={accountChange.account.account_id} />
            </>
          }
          variant={accountChange.kind === "restore" ? "primary" : "danger"}
          close={() => setAccountChange(undefined)}
          perform={async () => {
            const { account, kind } = accountChange;
            const result = await api.POST(accountActionPaths[kind], {
              params: { path: { account: account.account_id } },
              body: { expected_revision: account.revision },
            });
            if (result.response.status === 409) {
              await refreshMembers();
              throw new ValidationError(
                apiErrorCode(result.error) === "last_org_owner"
                  ? "members.lastActiveOwner"
                  : kind === "restore"
                    ? "members.restoreConflict"
                    : "members.accountConflict",
              );
            }
            checkApiResult(result);
            if (account.account_id === self) await reloadSession();
            await refreshMembers();
          }}
        />
      )}
    </>
  );
}

function EditOrgMemberRoleDialog({
  org,
  member,
  owner,
  close,
  refresh,
}: {
  org: string;
  member: Schema<"OrgMembership">;
  owner: boolean;
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [selectedRole, setSelectedRole] = useState<Schema<"OrgRole">>(
    member.role,
  );
  const demotingToViewer =
    member.role !== "viewer" && selectedRole === "viewer";
  return (
    <Dialog open close={close} title={t("org.changeRole")}>
      <OperationForm
        label={t("common.save")}
        quotaOrg={org}
        onSubmit={async (data) => {
          const value = field(data, "role");
          if (
            value !== "viewer" &&
            value !== "member" &&
            !(owner && (value === "admin" || value === "owner"))
          )
            return;
          authorized(
            await api.PUT(
              "/api/browser/organizations/{org}/members/{account}",
              {
                params: {
                  path: { org, account: member.account_id },
                },
                body: { role: value },
              },
            ),
          );
          close();
          await refresh();
        }}
      >
        <Field label={member.display_name}>
          <Select
            name="role"
            value={selectedRole}
            onValueChange={(next) => {
              if (
                next === "viewer" ||
                next === "member" ||
                next === "admin" ||
                next === "owner"
              )
                setSelectedRole(next);
            }}
          >
            {(owner ? ([...roles, "owner"] as const) : roles.slice(0, 2)).map(
              (role) => (
                <Option key={role} value={role}>
                  {t(roleLabels[role])}
                </Option>
              ),
            )}
          </Select>
        </Field>
        {demotingToViewer && (
          <aside className="notice" role="status">
            {t("members.demoteViewerPersonalWarning")}
          </aside>
        )}
      </OperationForm>
    </Dialog>
  );
}

function CreateLocalAccount({
  close,
  refresh,
}: {
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const [temporaryPassword, setTemporaryPassword] = useState<string>();
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      open
      close={close}
      title={t("members.createLocalAccount")}
      dismissible={!pending}
    >
      {temporaryPassword ? (
        <>
          <p>{t("members.temporaryPasswordDetail")}</p>
          <CodeBlock code={temporaryPassword} />
        </>
      ) : (
        <OperationForm
          label={t("members.createLocalAccount")}
          onPendingChange={setPending}
          onSubmit={async (data) => {
            const password = crypto.randomUUID();
            required(
              await api.POST("/api/browser/accounts", {
                body: {
                  display_name: field(data, "name"),
                  email: field(data, "email"),
                  password,
                },
              }),
            );
            setTemporaryPassword(password);
            void refresh();
          }}
        >
          <Field label={t("auth.name")}>
            <Input autoFocus name="name" autoComplete="off" required />
          </Field>
          <Field label={t("auth.email")}>
            <Input type="email" name="email" autoComplete="off" required />
          </Field>
        </OperationForm>
      )}
    </Dialog>
  );
}

function Invites({
  path,
  scope,
  editable,
  revocable = editable,
  canReadUsage,
}: {
  canReadUsage: boolean;
  editable: boolean;
  revocable?: boolean;
} & (
  | { scope: "organization"; path: { org: string } }
  | { scope: "workspace"; path: ScopePath }
)) {
  const { locale, t } = useLocale();
  const action = useAction();
  const [url, setUrl] = useState("");
  const [create, setCreate] = useState(false);
  const submitButton = useRef<HTMLButtonElement>(null);
  const [inviteRole, setInviteRole] =
    useState<Schema<"WorkspaceRole">>("member");
  const orgOnly = scope === "organization";
  const usage = readable(
    useQuery({
      ...organizationUsageOptions(path.org),
      enabled: canReadUsage && editable && create && !url,
    }),
  );
  const seats = canReadUsage ? usage?.seats : undefined;
  const needsSeat =
    inviteRole !== "viewer" &&
    seats?.limit != null &&
    seats.used >= seats.limit;
  const invites = useQuery({
    queryKey:
      scope === "workspace"
        ? workspaceKey(path, "invites", "list")
        : orgKey(path.org, "invites", "list"),
    meta: { clearOnAccessLoss: true },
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
  const visibleInvites = readable(invites);
  const manage = editable && !accessLost(invites.error);
  const canRevoke = revocable && !accessLost(invites.error);
  return (
    <section
      className="member-section"
      aria-label={t("members.invitationLinks")}
    >
      {(scope === "organization" || manage) && (
        <div className="row spread member-section-heading">
          {scope === "organization" && <h2>{t("members.invitationLinks")}</h2>}
          {manage && (
            <Button
              variant="primary"
              onClick={() => {
                setUrl("");
                setInviteRole("member");
                setCreate(true);
              }}
            >
              {t("members.createInvitation")}
            </Button>
          )}
        </div>
      )}
      <p>{t("members.shareOneTimeLinksWithThePeople")}</p>
      {invites.isPending && <Skeleton />}
      <ErrorState error={invites.error} again={() => void invites.refetch()} />
      {visibleInvites?.length === 0 && (
        <EmptyState
          variant="section"
          title={t("members.noInvitationLinks")}
          detail={t("members.newInvitationsAppearHereUntilTheyExpire")}
        />
      )}
      {visibleInvites && visibleInvites.length > 0 && (
        <ul className="people collection-list">
          {visibleInvites.map((invite) => (
            <li className="row spread member-row" key={invite.invite_id}>
              <div className="row">
                <Pill>{t(roleLabels[invite.role])}</Pill>
                <small>
                  {invite.uses_count} /{" "}
                  {invite.max_uses ?? t("members.unlimited")}{" "}
                  {t("members.used")}
                </small>
                {invite.expires_at && (
                  <small>
                    {t("members.expires")}{" "}
                    {formatDate(locale, invite.expires_at, {
                      dateStyle: "medium",
                    })}
                  </small>
                )}
              </div>
              {canRevoke && (
                <Button
                  variant="quiet"
                  disabled={action.pending}
                  onClick={() =>
                    void action.run(async () => {
                      const target = { invite: invite.invite_id };
                      ensureOk(
                        (
                          await (orgOnly
                            ? api.DELETE(
                                "/api/browser/organizations/{org}/invites/{invite}",
                                { params: { path: { ...path, ...target } } },
                              )
                            : api.DELETE(
                                "/api/browser/organizations/{org}/workspaces/{workspace}/invites/{invite}",
                                { params: { path: { ...path, ...target } } },
                              ))
                        ).response,
                      );
                      await invites.refetch();
                    })
                  }
                >
                  {t("members.revoke")}
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
      {!create && <ErrorState error={action.error} />}
      <Dialog
        open={manage && create}
        close={() => {
          setCreate(false);
          setUrl("");
        }}
        title={t("members.createOneTimeInvitation")}
      >
        {url ? (
          <>
            <p>{t("members.copyTheLinkNowOwlspaceWillNot")}</p>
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
                  throw new ValidationError("validation.inviteToken");
                setUrl(appUrl(`/invite/${issued.token}`));
                await invites.refetch();
              });
            }}
          >
            <Field label={t("auth.inviteRole")}>
              <Select
                name="role"
                value={inviteRole}
                onValueChange={(role) => {
                  if (
                    role === "viewer" ||
                    role === "member" ||
                    role === "admin"
                  )
                    setInviteRole(role);
                }}
              >
                {roleChoices(t)}
              </Select>
            </Field>
            {needsSeat && (
              <aside className="notice stack" role="status">
                <span>{t("limits.inviteNeedsSeat")}</span>
                <div className="row collab-wrap">
                  <Button
                    size="sm"
                    disabled={action.pending}
                    onClick={() => {
                      setInviteRole("viewer");
                      submitButton.current?.focus();
                    }}
                  >
                    {t("limits.inviteAsViewer")}
                  </Button>
                  <OrganizationLimitAction
                    org={path.org}
                    context="seats"
                    manageUrl={usage?.manage_url}
                  />
                </div>
              </aside>
            )}
            <p>{t("members.theLinkCanBeUsedOnceAnd")}</p>
            <ErrorState error={action.error} quotaOrg={path.org} />
            <Button
              ref={submitButton}
              type="submit"
              variant="primary"
              disabled={action.pending}
            >
              {t("members.createInvitationLink")}
            </Button>
          </form>
        )}
      </Dialog>
    </section>
  );
}

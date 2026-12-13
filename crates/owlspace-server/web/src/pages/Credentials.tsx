import { SegmentedControl } from "../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { NavLink } from "react-router";
import { api, ensureOk, required, type Schema } from "../api/session";
import {
  authorizedData,
  ConfirmAction,
  localOnly,
  ScopeFields,
  SecretReveal,
  selectedScopes,
  Time,
  VerifiedForm,
  type AuthModes,
  type Reveal,
  type ScopeSelection,
} from "../components/ui/Operations";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Select,
  Skeleton,
  Option,
} from "../components/ui";
import { field } from "../components/ui/action";
import type { Org } from "../routes";
import { WorkspaceHeading } from "./Workspace";

export function AccountTabs({
  profile,
  credentials,
}: {
  profile: string;
  credentials: string;
}) {
  return (
    <nav aria-label="Account settings" className="operation-tabs">
      <NavLink to={profile} end>
        Profile &amp; theme
      </NavLink>
      <NavLink to={credentials} end>
        Credentials
      </NavLink>
    </nav>
  );
}

type Kind = "oauth" | "pat" | "code";
type IssueKind = "mcp" | "pat" | "code";
type Entry = {
  kind: Kind;
  id: string;
  label: string;
  surface: Schema<"PatSurface">;
  created?: string;
  expires?: string | null | undefined;
  patExpires?: string | null | undefined;
  setup?: string | null | undefined;
  workspaces: Schema<"PatWorkspace">[];
};
const issueTitles: Record<IssueKind, string> = {
  mcp: "MCP API key",
  pat: "Scoped PAT",
  code: "One-time setup code",
};
const kinds: Record<Kind, string> = {
  oauth: "OAuth grant",
  pat: "Personal access token",
  code: "Pending setup code",
};
const surfaceName = (surface: Schema<"PatSurface">) =>
  surface === "mcp_only" ? "MCP only" : "All supported surfaces";

function IssueCredential({
  org,
  modes,
  close,
  issued,
}: {
  org: Org;
  modes: AuthModes;
  close: () => void;
  issued: () => void;
}) {
  const [reveal, setReveal] = useState<Reveal | null>(null);
  const [issuing, setIssuing] = useState(false);
  const [kind, setKind] = useState<IssueKind>("mcp");
  const [selection, setSelection] = useState<ScopeSelection>({});
  const choices = org.workspaces.map((ws) => ({
    id: ws.workspace_id,
    name: ws.name,
    canWrite:
      org.role !== "viewer" &&
      ws.effective_role !== "viewer" &&
      ws.lifecycle === "active",
  }));
  const workspaces = selectedScopes(choices, selection);
  if (reveal) return <SecretReveal reveal={reveal} close={close} />;
  return (
    <Dialog title="Create credential" open close={close} dismissible={!issuing}>
      <VerifiedForm
        onPendingChange={setIssuing}
        local={localOnly(modes)}
        label={`Create ${issueTitles[kind]}`}
        disabled={workspaces.length === 0 || workspaces.length > 100}
        onSubmit={async (form) => {
          const date = field(form, "expires");
          const expires_at = date ? new Date(date).toISOString() : null;
          const surface =
            kind === "mcp" ||
            (kind === "code" && field(form, "surface") === "mcp_only")
              ? "mcp_only"
              : "all";
          const body = {
            organization_id: org.organization_id,
            label: field(form, "label").trim(),
            surface,
            expires_at,
            workspaces,
          } satisfies Schema<"PatRequest">;
          if (kind === "code") {
            const data = authorizedData(
              await api.POST("/api/browser/pat-exchange-codes", { body }),
            );
            setReveal({
              label: "One-time setup code",
              value: data.code,
              setupId: data.exchange.setup_id,
              command: "owlspace auth exchange --profile default",
              detail:
                "Paste the code into the hidden prompt within 10 minutes. The command does not contain the code.",
            });
          } else {
            const data = authorizedData(
              await api.POST("/api/browser/pats", { body }),
            );
            setReveal({ label: issueTitles[kind], value: data.token });
          }
          issued();
        }}
      >
        {(pending) => (
          <fieldset className="operation-fieldset stack" disabled={pending}>
            <Field label="Credential type">
              <Select
                value={kind}
                onValueChange={(nextValue) => {
                  const type = nextValue;
                  if (type === "mcp" || type === "pat" || type === "code")
                    setKind(type);
                }}
              >
                {Object.entries(issueTitles).map(([id, title]) => (
                  <Option key={id} value={id}>
                    {title}
                  </Option>
                ))}
              </Select>
            </Field>
            <p className="muted">
              {kind === "code"
                ? "Redeem this single-use code with the OwlSpace CLI within 10 minutes."
                : kind === "mcp"
                  ? "Connect a client to Remote MCP with a fixed scope."
                  : "Use a personal token across supported CLI, API, and MCP surfaces."}
            </p>
            <Field label="Label">
              <Input
                name="label"
                placeholder="e.g. Desktop MCP client"
                maxLength={100}
                required
              />
            </Field>
            {kind === "code" && (
              <Field label="Token surface">
                <SegmentedControl
                  name="surface"
                  defaultValue="all"
                  options={[
                    { value: "mcp_only", label: "MCP only" },
                    { value: "all", label: "Full access" },
                  ]}
                />
              </Field>
            )}
            <Field
              label={
                kind === "code"
                  ? "Redeemed token expiry (optional)"
                  : "Expires (optional)"
              }
            >
              <Input name="expires" type="datetime-local" />
            </Field>
            <ScopeFields
              choices={choices}
              selected={selection}
              update={setSelection}
            />
            {workspaces.length > 100 && (
              <p role="alert">Select up to 100 Workspaces.</p>
            )}
          </fieldset>
        )}
      </VerifiedForm>
    </Dialog>
  );
}

async function removeCredential(org: string, entry: Entry) {
  const { id } = entry;
  const result =
    entry.kind === "oauth"
      ? await api.DELETE(
          "/api/browser/organizations/{org}/oauth-grants/{grant}",
          { params: { path: { org, grant: id } } },
        )
      : entry.kind === "pat"
        ? await api.DELETE("/api/browser/organizations/{org}/pats/{id}", {
            params: { path: { org, id } },
          })
        : await api.DELETE(
            "/api/browser/organizations/{org}/pat-exchange-codes/{id}",
            { params: { path: { org, id } } },
          );
  ensureOk(result.response);
}

function CredentialList({
  org,
  capabilities,
}: {
  org: Org;
  capabilities: AuthModes;
}) {
  const params = { path: { org: org.organization_id } };
  const grants = useQuery({
    queryKey: ["oauth-grants", org.organization_id],
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/oauth-grants", {
          params,
          signal,
        }),
      ),
  });
  const tokens = useQuery({
    queryKey: ["pat-credentials", org.organization_id],
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/pat-credentials", {
          params,
          signal,
        }),
      ),
  });
  const [dialog, setDialog] = useState<"issue" | Entry | null>(null);
  const refresh = () => {
    void grants.refetch();
    void tokens.refetch();
  };
  const entries: Entry[] = [
    ...(grants.data ?? []).map((entry) => ({
      ...entry,
      kind: "oauth" as const,
      label: entry.client_name,
      surface: "mcp_only" as const,
      created: entry.created_at,
      expires: entry.expires_at,
    })),
    ...(tokens.data?.pats ?? []).map((entry) => ({
      ...entry,
      kind: "pat" as const,
      expires: entry.expires_at,
      setup: entry.setup_id,
    })),
    ...(tokens.data?.pending_codes ?? []).map((entry) => ({
      ...entry,
      kind: "code" as const,
      id: entry.setup_id,
      expires: entry.expires_at,
      patExpires: entry.pat_expires_at,
      setup: entry.setup_id,
    })),
  ];
  const names = new Map(org.workspaces.map((ws) => [ws.workspace_id, ws.name]));
  const pending = grants.isPending || tokens.isPending;
  const error = grants.error ?? tokens.error;
  return (
    <section
      className="operation-section"
      aria-label="Organization credentials"
    >
      <header className="row spread operation-wrap operation-section-head">
        <div>
          <h2>Issued credentials</h2>
          <p className="muted">
            {org.name} ·{" "}
            {pending
              ? "Loading…"
              : error
                ? "Partial results"
                : `${entries.length} total`}
          </p>
        </div>
        <Button
          variant="primary"
          disabled={org.suspended || !org.workspaces.length}
          onClick={() => setDialog("issue")}
        >
          Create credential
        </Button>
      </header>
      <ErrorState error={error} again={refresh} />
      {pending && <Skeleton label="Loading credentials" />}
      {!pending && !error && !entries.length && (
        <EmptyState
          title="No credentials issued"
          detail="Create a credential for a client, or approve an MCP connection to see it here."
        />
      )}
      {entries.length > 0 && (
        <ul className="operation-list credential-list">
          {entries.map((entry) => (
            <li key={`${entry.kind}:${entry.id}`} className="operation-card">
              <div className="row spread operation-wrap">
                <div>
                  <p className="eyebrow">{kinds[entry.kind]}</p>
                  <h2>{entry.label}</h2>
                </div>
                <Button
                  onClick={() => setDialog(entry)}
                  aria-label={`${entry.kind === "code" ? "Cancel" : "Revoke"} ${entry.label}`}
                >
                  {entry.kind === "code" ? "Cancel code" : "Revoke"}
                </Button>
              </div>
              <dl className="operation-facts credential-facts">
                <div>
                  <dt>Surface</dt>
                  <dd>
                    <Pill>{surfaceName(entry.surface)}</Pill>
                  </dd>
                </div>
                <div>
                  <dt>{entry.kind === "code" ? "Code expires" : "Expires"}</dt>
                  <dd>
                    <Time value={entry.expires} fallback="No expiry" />
                  </dd>
                </div>
                {entry.created && (
                  <div>
                    <dt>Created</dt>
                    <dd>
                      <Time value={entry.created} />
                    </dd>
                  </div>
                )}
                {entry.kind === "code" && (
                  <div>
                    <dt>Redeemed token expires</dt>
                    <dd>
                      <Time value={entry.patExpires} fallback="No expiry" />
                    </dd>
                  </div>
                )}
              </dl>
              <div className="row operation-wrap credential-scopes">
                {entry.workspaces.map((ws) => (
                  <Pill key={ws.workspace_id}>
                    {names.get(ws.workspace_id) ?? ws.workspace_id} ·{" "}
                    {ws.scope === "write" ? "Read and write" : "Read"}
                  </Pill>
                ))}
              </div>
              {entry.setup && (
                <p className="muted credential-setup">
                  Setup ID <code dir="ltr">{entry.setup}</code>
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
      {dialog === "issue" && (
        <IssueCredential
          org={org}
          modes={capabilities}
          close={() => setDialog(null)}
          issued={refresh}
        />
      )}
      {dialog && dialog !== "issue" && (
        <ConfirmAction
          title={
            dialog.kind === "code"
              ? "Cancel this setup code?"
              : "Revoke this credential?"
          }
          label={dialog.kind === "code" ? "Cancel code" : "Revoke"}
          detail={`“${dialog.label}” will stop working immediately.`}
          close={() => setDialog(null)}
          perform={async () => {
            await removeCredential(org.organization_id, dialog);
            refresh();
          }}
        />
      )}
    </section>
  );
}

export function Credentials({
  session,
  capabilities,
  initialOrg,
}: {
  session: Schema<"SessionContext">;
  capabilities: Schema<"CapabilitiesResponse">;
  initialOrg?: Org;
}) {
  const [orgId, setOrgId] = useState(
    initialOrg?.organization_id ??
      session.organizations[0]?.organization_id ??
      "",
  );
  const org =
    session.organizations.find(
      (candidate) => candidate.organization_id === orgId,
    ) ?? session.organizations[0];
  return (
    <>
      <WorkspaceHeading
        title="Credentials"
        detail="Manage the clients, tokens, and one-time codes that can access your Workspaces."
      />
      {capabilities.tenancy_mode === "multi_organization" && org && (
        <div className="operation-filter">
          <Field label="Credential Organization">
            <Select
              value={org.organization_id}
              onValueChange={(nextValue) => setOrgId(nextValue)}
            >
              {session.organizations.map((entry) => (
                <Option
                  key={entry.organization_id}
                  value={entry.organization_id}
                >
                  {entry.name}
                </Option>
              ))}
            </Select>
          </Field>
        </div>
      )}
      {org ? (
        <CredentialList
          key={org.organization_id}
          org={org}
          capabilities={capabilities}
        />
      ) : (
        <EmptyState
          title="No Organization access"
          detail="Join an Organization before creating credentials."
        />
      )}
    </>
  );
}

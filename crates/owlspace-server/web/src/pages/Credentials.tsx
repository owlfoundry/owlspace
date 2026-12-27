import { personalExchangeCommand } from "../api/runtime-commands";
import { useLocale, type Key } from "../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import {
  api,
  ensureOk,
  required,
  sessionProof,
  type Schema,
} from "../api/session";
import { readable } from "../api/workspace";
import {
  authorizedData,
  ConfirmAction,
  ScopeFields,
  SecretReveal,
  selectedScopes,
  Time,
  OperationForm,
  type Reveal,
  type ScopeSelection,
} from "../components/ui/Operations";
import {
  Button,
  CodeBlock,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Icon,
  DatePicker,
  Input,
  Pill,
  SegmentedControl,
  Select,
  Skeleton,
  Option,
} from "../components/ui";
import { field } from "../components/ui/action";
import { useNavigationLock } from "../components/ui/navigation-lock";
import type { Org } from "../routes";
import { WorkspaceHeading } from "./Workspace";
import { CredentialGuide } from "./SettingsGuides";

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
const issueTitles = {
  mcp: "credential.issueMcp",
  pat: "credential.issuePat",
  code: "credentials.cliSignInCode",
} satisfies Record<IssueKind, Key>;
const kinds = {
  oauth: "credential.oauthGrant",
  pat: "credential.personalToken",
  code: "credential.pendingCode",
} satisfies Record<Kind, Key>;
const credentialWorkspaces = (org: Org) =>
  org.workspaces.filter((workspace) => workspace.lifecycle !== "deleted");

const surfaceName = (surface: Schema<"PatSurface">) =>
  surface === "mcp_only"
    ? ("oauth.only" as const)
    : ("credentials.fullAccess" as const);

export function remoteMcpEndpoint(
  origin = typeof location !== "undefined" ? location.origin : "",
) {
  if (origin && /^https?:\/\//i.test(origin)) {
    return new URL("/api/mcp", origin).href;
  }
  return "/api/mcp";
}

export type IssuedCredentialScope = {
  account: string;
  organizationId: string;
  workspaces: readonly Schema<"PatWorkspace">[];
};

export function isIssuedCredentialAccessible(
  issued: IssuedCredentialScope,
  session: Pick<Schema<"SessionContext">, "account_id"> & {
    organizations?: readonly Org[] | undefined;
  },
) {
  if (session.account_id !== issued.account) return false;
  const org = (session.organizations ?? []).find(
    (entry) => entry.organization_id === issued.organizationId,
  );
  if (!org || org.suspended || issued.workspaces.length === 0) return false;
  return issued.workspaces.every(({ workspace_id, scope }) => {
    const ws = org.workspaces.find(
      (entry) =>
        entry.workspace_id === workspace_id && entry.lifecycle !== "deleted",
    );
    if (!ws) return false;
    if (scope === "write") {
      return (
        org.role !== "viewer" &&
        ws.effective_role !== "viewer" &&
        ws.lifecycle === "active"
      );
    }
    return true;
  });
}

type IssuedReveal = IssuedCredentialScope & {
  kind: IssueKind;
  reveal: Reveal;
  setupId?: string | undefined;
};

function IssueCredential({
  org,
  session,
  close,
  issued,
}: {
  org: Org;
  session: Schema<"SessionContext">;
  close: () => void;
  issued: () => void;
}) {
  const { t } = useLocale();
  const account = session.account_id;
  const [issuedReveal, setIssuedReveal] = useState<IssuedReveal | null>(null);
  const [issuing, setIssuing] = useState(false);
  const [kind, setKind] = useState<IssueKind>("mcp");
  const [selection, setSelection] = useState<ScopeSelection>({});
  useNavigationLock(issuing);

  const revealAccessible =
    issuedReveal !== null &&
    isIssuedCredentialAccessible(issuedReveal, session);
  useEffect(() => {
    if (issuedReveal && !revealAccessible) {
      setIssuedReveal(null);
      close();
    }
  }, [issuedReveal, revealAccessible, close]);

  const choices = credentialWorkspaces(org).map((ws) => ({
    id: ws.workspace_id,
    name: ws.name,
    canWrite:
      org.role !== "viewer" &&
      ws.effective_role !== "viewer" &&
      ws.lifecycle === "active",
  }));
  const workspaces = selectedScopes(choices, selection);
  if (issuedReveal) {
    if (!revealAccessible) return null;
    const mcpUrl = remoteMcpEndpoint();
    return (
      <SecretReveal reveal={issuedReveal.reveal} close={close}>
        {issuedReveal.kind === "code" ? (
          issuedReveal.setupId ? (
            <div className="stack credential-reveal-extra">
              <CodeBlock
                code={issuedReveal.setupId}
                language={t("secrets.setupId")}
                wrap
              />
              <p className="muted">{t("credentials.setupIdSeparateHint")}</p>
            </div>
          ) : null
        ) : (
          <div className="stack credential-reveal-extra">
            <CodeBlock
              code={mcpUrl}
              language={t("credentials.remoteMcpEndpoint")}
              wrap
            />
            <p className="muted">
              {t(
                issuedReveal.kind === "mcp"
                  ? "credentials.mcpFixedKeyRevealHint"
                  : "credentials.patRevealHint",
              )}
            </p>
          </div>
        )}
      </SecretReveal>
    );
  }
  return (
    <Dialog
      title={t("credentials.createCredential")}
      open
      close={close}
      dismissible={!issuing}
    >
      <OperationForm
        onPendingChange={setIssuing}
        label={t("credentials.createCredential")}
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
          const proof = sessionProof(
            account,
            ...workspaces.map(({ workspace_id }) => ({
              org: org.organization_id,
              workspace: workspace_id,
            })),
          );
          if (kind === "code") {
            const data = authorizedData(
              await api.POST("/api/browser/pat-exchange-codes", {
                body,
                headers: proof(),
              }),
            );
            proof();
            const issuedWorkspaces = data.exchange?.workspaces ?? workspaces;
            const nextReveal: IssuedReveal = {
              account,
              organizationId:
                data.exchange?.organization_id ?? org.organization_id,
              workspaces: issuedWorkspaces,
              kind,
              setupId: data.exchange?.setup_id,
              reveal: {
                label: t(issueTitles.code),
                command: personalExchangeCommand(data.code),
              },
            };
            issued();
            if (isIssuedCredentialAccessible(nextReveal, session)) {
              setIssuedReveal(nextReveal);
            } else {
              close();
            }
          } else {
            const data = authorizedData(
              await api.POST("/api/browser/pats", { body, headers: proof() }),
            );
            proof();
            const issuedWorkspaces = data.pat?.workspaces ?? workspaces;
            const nextReveal: IssuedReveal = {
              account,
              organizationId: data.pat?.organization_id ?? org.organization_id,
              workspaces: issuedWorkspaces,
              kind,
              reveal: {
                label: t(issueTitles[kind]),
                value: data.token,
              },
            };
            issued();
            if (isIssuedCredentialAccessible(nextReveal, session)) {
              setIssuedReveal(nextReveal);
            } else {
              close();
            }
          }
        }}
      >
        {(pending) => (
          <fieldset className="operation-fieldset stack" disabled={pending}>
            <Field label={t("credentials.credentialType")}>
              <Select
                controlSize="md"
                value={kind}
                onValueChange={(nextValue) => {
                  const type = nextValue;
                  if (type === "mcp" || type === "pat" || type === "code")
                    setKind(type);
                }}
              >
                {Object.entries(issueTitles).map(([id, title]) => (
                  <Option key={id} value={id}>
                    {t(title)}
                  </Option>
                ))}
              </Select>
            </Field>
            <p className="muted">
              {kind === "code"
                ? t("credentials.redeemThisSingleUseCodeWithThe")
                : kind === "mcp"
                  ? t("credentials.connectAClientToRemoteMcpWith")
                  : t("credentials.useAPersonalTokenAcrossSupportedCli")}
            </p>
            <Field label={t("credentials.label")}>
              <Input
                controlSize="lg"
                name="label"
                placeholder={t("credentials.eGDesktopMcpClient")}
                maxLength={100}
                required
              />
            </Field>
            {kind === "code" && (
              <Field label={t("credentials.tokenSurface")}>
                <SegmentedControl
                  name="surface"
                  defaultValue="all"
                  options={[
                    { value: "mcp_only", label: t("oauth.only") },
                    { value: "all", label: t("credentials.fullAccess") },
                  ]}
                />
              </Field>
            )}
            <Field
              label={
                kind === "code"
                  ? t("credentials.redeemedTokenExpiryOptional")
                  : t("credentials.expiresOptional")
              }
            >
              <DatePicker name="expires" withTime />
            </Field>
            <ScopeFields
              choices={choices}
              selected={selection}
              update={setSelection}
            />
            {workspaces.length > 100 && <p role="alert">{t("oauth.limit")}</p>}
          </fieldset>
        )}
      </OperationForm>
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
  session,
}: {
  org: Org;
  session: Schema<"SessionContext">;
}) {
  const { t } = useLocale();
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
  const [issuing, setIssuing] = useState(false);
  const [dialog, setDialog] = useState<Entry | null>(null);
  const refresh = () => {
    void grants.refetch();
    void tokens.refetch();
  };
  const tokenData = readable(tokens);
  const entries: Entry[] = [
    ...(readable(grants) ?? []).map((entry) => ({
      ...entry,
      kind: "oauth" as const,
      label: entry.client_name,
      surface: "mcp_only" as const,
      created: entry.created_at,
      expires: entry.expires_at,
    })),
    ...(tokenData?.pats ?? []).map((entry) => ({
      ...entry,
      kind: "pat" as const,
      expires: entry.expires_at,
      setup: entry.setup_id,
    })),
    ...(tokenData?.pending_codes ?? []).map((entry) => ({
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
  const canIssue = !org.suspended && credentialWorkspaces(org).length > 0;
  const create = canIssue && (
    <Button
      variant="primary"
      icon={<Icon name="plus" />}
      onClick={() => setIssuing(true)}
    >
      {t("credentials.createCredential")}
    </Button>
  );
  return (
    <section
      className="credential-section"
      aria-label={t("credentials.organizationCredentials")}
    >
      <WorkspaceHeading title={t("settings.credentials")}>
        {!pending && !error && entries.length > 0 && create}
      </WorkspaceHeading>
      <section
        className="credential-mcp-card stack"
        aria-label={t("credentials.remoteMcpTitle")}
      >
        <CodeBlock
          code={remoteMcpEndpoint()}
          language={t("credentials.remoteMcpTitle")}
          wrap
        />
        <p className="muted">{t("credentials.remoteMcpGuidance")}</p>
      </section>
      <ErrorState error={error} again={refresh} />
      {pending && <Skeleton label={t("credentials.loadingCredentials")} />}
      {!pending && !error && !entries.length && (
        <EmptyState
          icon="lock"
          illustration={canIssue && <CredentialGuide />}
          title={t("credentials.noCredentialsIssued")}
          detail={t(
            canIssue
              ? "credentials.emptyCreateDetail"
              : "credentials.emptyReadDetail",
          )}
        >
          {canIssue ? create : undefined}
        </EmptyState>
      )}
      {entries.length > 0 && (
        <>
          <p className="credential-count">
            {error
              ? t("credentials.partialResults")
              : t("credential.total", { count: entries.length })}
          </p>
          <ul className="settings-list credential-list collection-list">
            {entries.map((entry) => (
              <li key={`${entry.kind}:${entry.id}`} className="credential-row">
                <div className="row spread operation-wrap">
                  <div>
                    <p className="eyebrow">{t(kinds[entry.kind])}</p>
                    <h2>{entry.label}</h2>
                  </div>
                  <Button
                    size="sm"
                    variant="quiet"
                    onClick={() => setDialog(entry)}
                    aria-label={t(
                      entry.kind === "code"
                        ? "credential.cancelNamed"
                        : "credential.revokeNamed",
                      { name: entry.label },
                    )}
                  >
                    {entry.kind === "code"
                      ? t("credentials.cancelCode")
                      : t("members.revoke")}
                  </Button>
                </div>
                <dl className="operation-facts credential-facts">
                  <div>
                    <dt>{t("credentials.surface")}</dt>
                    <dd>
                      <Pill>{t(surfaceName(entry.surface))}</Pill>
                    </dd>
                  </div>
                  <div>
                    <dt>
                      {entry.kind === "code"
                        ? t("credentials.codeExpires")
                        : t("members.expires")}
                    </dt>
                    <dd>
                      <Time
                        value={entry.expires}
                        fallback={t("credential.noExpiry")}
                      />
                    </dd>
                  </div>
                  {entry.created && (
                    <div>
                      <dt>{t("credentials.created")}</dt>
                      <dd>
                        <Time value={entry.created} />
                      </dd>
                    </div>
                  )}
                  {entry.kind === "code" && (
                    <div>
                      <dt>{t("credentials.redeemedTokenExpires")}</dt>
                      <dd>
                        <Time
                          value={entry.patExpires}
                          fallback={t("credential.noExpiry")}
                        />
                      </dd>
                    </div>
                  )}
                </dl>
                <div className="row operation-wrap credential-scopes">
                  {entry.workspaces.map((ws) => (
                    <Pill key={ws.workspace_id}>
                      {names.get(ws.workspace_id) ?? ws.workspace_id} ·{" "}
                      {ws.scope === "write"
                        ? t("oauth.write")
                        : t("common.read")}
                    </Pill>
                  ))}
                </div>
                {entry.setup && (
                  <p className="muted credential-setup">
                    {t("secrets.setupId")} <code dir="ltr">{entry.setup}</code>
                  </p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
      {canIssue && issuing && (
        <IssueCredential
          org={org}
          session={session}
          close={() => setIssuing(false)}
          issued={refresh}
        />
      )}
      {dialog && (
        <ConfirmAction
          title={
            dialog.kind === "code"
              ? t("credentials.cancelThisSetupCode")
              : t("credentials.revokeThisCredential")
          }
          label={
            dialog.kind === "code"
              ? t("credentials.cancelCode")
              : t("members.revoke")
          }
          detail={t("credential.stop", { name: dialog.label })}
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
  org,
}: {
  session: Schema<"SessionContext">;
  org: Org | undefined;
}) {
  const { t } = useLocale();
  return org ? (
    <CredentialList key={org.organization_id} org={org} session={session} />
  ) : (
    <>
      <WorkspaceHeading title={t("settings.credentials")} />
      <EmptyState
        icon="lock"
        title={t("credentials.noOrganizationAccess")}
        detail={t("credentials.joinAnOrganizationBeforeCreatingCredentials")}
      />
    </>
  );
}

import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  cloudAgentCapabilities,
  workspaceCapabilities,
} from "../../api/capabilities";
import { attachMachine, cloudOrg } from "../../api/cloud";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
import { workspaceMachineOptions } from "../../components/ProjectPicker";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Pill,
  SegmentedControl,
  Skeleton,
} from "../../components/ui";
import { ConfirmAction, type AuthModes } from "../../components/ui/Operations";
import { useAction } from "../../components/ui/action";
import { languageTag } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { MachineMark } from "../fleet/Runtime";
import { WorkspaceHeading, type WorkspaceProps } from "../Workspace";
import { Catalog } from "./Catalog";
import { CloudAgents } from "./CloudAgents";
import { CloudWebhook } from "./CloudWebhook";
import { ConnectionForm } from "./ConnectionForms";
import { kinds, ProviderIcon, ProviderLabel } from "./providers";

type Connection = Schema<"CloudConnection">;
type Provider = Schema<"CloudProviderKind">;
const connectionsKey = (org: string) => ["cloud-connections", org];
export function useCloudConnections(org: string, enabled: boolean) {
  return useQuery({
    queryKey: connectionsKey(org),
    enabled,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudOrg}/connections`, {
          params: { path: { org } },
          signal,
        }),
      ),
  });
}

export function ConnectOptions({
  close,
  select,
  local,
}: {
  close: () => void;
  select: (_kind: Provider) => void;
  local?: () => void;
}) {
  const { t } = useLocale();
  return (
    <Dialog title={t("cloud.connectRuntime")} close={close} open>
      <div className="cloud-provider-grid">
        {local && (
          <button className="cloud-provider-card" onClick={local}>
            <MachineMark />
            <strong>{t("provider.local")}</strong>
          </button>
        )}
        {kinds.map((kind) => (
          <button
            className="cloud-provider-card"
            key={kind}
            onClick={() => select(kind)}
          >
            <ProviderIcon kind={kind} />
            <strong>
              <ProviderLabel kind={kind} />
            </strong>
          </button>
        ))}
      </div>
    </Dialog>
  );
}

function ConnectionCard({
  connection,
  org,
  workspace,
  modes,
  account,
  orgWide,
  attached,
  refresh,
}: WorkspaceProps & {
  connection: Connection;
  modes: AuthModes;
  account: string;
  orgWide: boolean;
  attached: boolean;
  refresh: () => void;
}) {
  const { t, locale } = useLocale();
  const auth = workspaceCapabilities(org, workspace);
  const owner = connection.owner_account_id === account;
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const path = { org: scope.org, machine_id: connection.machine_id };
  const [detail, setDetail] = useState<"catalog" | "webhook" | "agents">();
  const [edit, setEdit] = useState(false);
  const [confirm, setConfirm] = useState<"detach" | "disconnect">();
  const action = useAction();
  const choices = [
    { value: "catalog", label: t("cloud.catalog") },
    { value: "webhook", label: t("cloud.webhook") },
    ...(attached
      ? ([{ value: "agents", label: t("cloud.agents") }] as const)
      : []),
  ] as const;
  return (
    <li className="adv-card cloud-connection">
      <header className="row spread cloud-row">
        <div className="row cloud-provider">
          <ProviderIcon kind={connection.provider_kind} />
          <div>
            <strong>
              <bdi>{connection.name}</bdi>
            </strong>
            <p className="muted">
              <ProviderLabel kind={connection.provider_kind} />
            </p>
          </div>
        </div>
        <Button
          size="sm"
          aria-expanded={!!detail}
          onClick={() => setDetail(detail ? undefined : "catalog")}
        >
          {t(detail ? "common.hideDetails" : "common.details")}
        </Button>
      </header>
      <div className="row cloud-row">
        {connection.api_key_configured && <Pill>{t("cloud.configured")}</Pill>}
        {connection.catalog_refreshed_at && (
          <Pill>
            {t("cloud.refreshedAt", {
              time: new Intl.DateTimeFormat(languageTag(locale), {
                dateStyle: "medium",
                timeStyle: "short",
              }).format(new Date(connection.catalog_refreshed_at)),
            })}
          </Pill>
        )}
        <Pill>
          {t(
            connection.webhook_secret_configured
              ? "cloud.webhookSet"
              : "cloud.webhookMissing",
          )}
        </Pill>
        {attached && <Pill>{workspace.name}</Pill>}
      </div>
      <div className="row cloud-row">
        {auth.organizationWrite && (
          <Button size="sm" onClick={() => setEdit(true)}>
            {t("cloud.edit")}
          </Button>
        )}
        {!attached && owner && auth.workspaceWrite && (
          <Button
            size="sm"
            disabled={action.pending}
            onClick={() =>
              void action.run(async () => {
                ensureOk(
                  (
                    await api.PUT(attachMachine, {
                      params: {
                        path: { ...scope, machine: connection.machine_id },
                      },
                    })
                  ).response,
                );
                refresh();
              })
            }
          >
            {action.pending
              ? t("fleet.attaching")
              : t("connections.attachToWorkspace")}
          </Button>
        )}
        {attached && (owner || auth.organizationAdmin) && (
          <Button
            size="sm"
            variant="quiet-danger"
            onClick={() => setConfirm("detach")}
          >
            {t("cloud.detach")}
          </Button>
        )}
        {orgWide && auth.organizationAdmin && (
          <Button
            size="sm"
            variant="quiet-danger"
            onClick={() => setConfirm("disconnect")}
          >
            {t("cloud.disconnect")}
          </Button>
        )}
      </div>
      <ErrorState error={action.error} />
      {detail && (
        <div className="stack cloud-details-card">
          <SegmentedControl
            label={t("cloud.detail")}
            value={detail}
            onChange={setDetail}
            options={choices}
          />
          {detail === "catalog" && (
            <Catalog path={path} writable={auth.organizationWrite} />
          )}
          {detail === "webhook" && (
            <CloudWebhook
              path={path}
              modes={modes}
              writable={auth.organizationWrite}
              changed={refresh}
            />
          )}
          {detail === "agents" && attached && (
            <CloudAgents
              scope={scope}
              connection={connection}
              modes={modes}
              {...cloudAgentCapabilities(org, workspace, owner)}
            />
          )}
        </div>
      )}
      {edit && (
        <ConnectionForm
          org={org}
          kind={connection.provider_kind}
          connection={connection}
          modes={modes}
          close={() => setEdit(false)}
          done={(result, rotated) => {
            setEdit(false);
            queryClient.setQueryData<Connection[]>(
              connectionsKey(scope.org),
              (rows) =>
                rows?.map((row) =>
                  row.machine_id === result.machine_id ? result : row,
                ),
            );
            if (rotated) {
              for (const family of [
                "cloud-catalog",
                "cloud-webhook",
                "cloud-binding",
              ]) {
                void queryClient.resetQueries({
                  queryKey: [family, scope.org, connection.machine_id],
                });
              }
            }
            refresh();
          }}
        />
      )}
      {confirm && (
        <ConfirmAction
          title={
            confirm === "detach"
              ? t("connections.detachFromThisWorkspace")
              : t("connections.disconnectCloudService")
          }
          detail={
            confirm === "detach"
              ? t("connections.detachingRevokesThisWorkspaceSAgentCredentials")
              : t(
                  "connections.disconnectingAffectsTheEntireOrganizationAndRevokes",
                )
          }
          label={
            confirm === "detach" ? t("cloud.detach") : t("cloud.disconnect")
          }
          close={() => setConfirm(undefined)}
          perform={async () => {
            ensureOk(
              (confirm === "detach"
                ? await api.DELETE(attachMachine, {
                    params: {
                      path: { ...scope, machine: connection.machine_id },
                    },
                  })
                : await api.DELETE(`${cloudOrg}/connections/{machine_id}`, {
                    params: { path },
                  })
              ).response,
            );
            if (confirm === "detach" && detail === "agents")
              setDetail(undefined);
            refresh();
          }}
        />
      )}
    </li>
  );
}

export function Connections({
  org,
  workspace,
  tenancy,
  modes,
  account,
  orgWide = false,
  embedded = false,
  local,
  connect,
}: WorkspaceProps & {
  modes: AuthModes;
  account: string;
  orgWide?: boolean;
  embedded?: boolean;
  local?: () => void;
  connect?: { open: boolean; change: (_open: boolean) => void };
}) {
  const { t } = useLocale();
  const auth = workspaceCapabilities(org, workspace);
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const [adding, setAdding] = useState(false);
  const setConnectOpen = connect?.change ?? setAdding;
  const [selection, setSelection] = useState<Provider>();
  const connections = useCloudConnections(scope.org, auth.organizationAdmin);
  const machines = useQuery({
    ...workspaceMachineOptions(scope),
    enabled: auth.organizationAdmin,
  });
  if (!auth.organizationAdmin) return null;
  const rows = connections.data ?? [];
  const refresh = () => {
    void connections.refetch();
    void machines.refetch();
  };
  return (
    <section
      className="operations-page cloud-connections"
      aria-label={t("cloud.title")}
    >
      {embedded ? (
        <header className="row spread cloud-row">
          <h2>{t("cloud.title")}</h2>
          {auth.organizationWrite && !connect && (
            <Button onClick={() => setConnectOpen(true)}>
              {t("cloud.connect")}
            </Button>
          )}
        </header>
      ) : (
        <WorkspaceHeading title={t("cloud.title")}>
          {auth.organizationWrite && (
            <Button variant="primary" onClick={() => setConnectOpen(true)}>
              {t("cloud.connect")}
            </Button>
          )}
        </WorkspaceHeading>
      )}
      <ErrorState error={connections.error ?? machines.error} again={refresh} />
      {connections.isPending && <Skeleton label={t("cloud.loading")} />}
      {connections.isSuccess && !rows.length && (
        <EmptyState title={t("cloud.empty")} detail="" />
      )}
      <ul className="operation-list">
        {rows.map((conn) => (
          <ConnectionCard
            key={conn.machine_id}
            connection={conn}
            org={org}
            workspace={workspace}
            tenancy={tenancy}
            modes={modes}
            account={account}
            orgWide={orgWide}
            attached={
              !!machines.data?.some(
                (machine) => machine.machine_id === conn.machine_id,
              )
            }
            refresh={refresh}
          />
        ))}
      </ul>
      {(connect?.open ?? adding) && auth.organizationWrite && (
        <ConnectOptions
          close={() => setConnectOpen(false)}
          select={(kind) => {
            setConnectOpen(false);
            setSelection(kind);
          }}
          {...(local
            ? {
                local: () => {
                  setConnectOpen(false);
                  local();
                },
              }
            : {})}
        />
      )}
      {selection && (
        <ConnectionForm
          org={org}
          kind={selection}
          modes={modes}
          {...(!orgWide ? { workspace: scope.workspace } : {})}
          close={() => setSelection(undefined)}
          done={(conn) => {
            queryClient.setQueryData<Connection[]>(
              connectionsKey(scope.org),
              (current) => [
                ...(current ?? []).filter(
                  (item) => item.machine_id !== conn.machine_id,
                ),
                conn,
              ],
            );
            setSelection(undefined);
            refresh();
          }}
        />
      )}
    </section>
  );
}

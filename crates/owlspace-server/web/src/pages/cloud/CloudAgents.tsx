import { useLocale } from "../../i18n/provider";
import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { cloudWork, machineCredential } from "../../api/cloud";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
import {
  Button,
  CodeBlock,
  Dialog,
  ErrorState,
  Field,
  Input,
  Pill,
  Skeleton,
  SettingRow,
  ToggleSwitch,
} from "../../components/ui";
import {
  authorizedData,
  ConfirmAction,
  localOnly,
  VerifiedForm,
  type AuthModes,
} from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import { machineBindingOptions } from "../fleet/Agents";
import { BindingEditor } from "./BindingEditor";
import { catalogOptions, useCatalogRefresh } from "./Catalog";

type Scope = { org: string; workspace: string };
type Agent = Schema<"AgentRegistration">;
type Connection = Schema<"CloudConnection">;

function SetupFlow({
  scope,
  connection,
  modes,
  agent,
  mayWrite,
  canCleanup,
  canUnbind,
  credentialChanged,
  close,
  refresh,
}: {
  scope: Scope;
  connection: Connection;
  modes: AuthModes;
  agent?: Agent;
  mayWrite: boolean;
  canCleanup: boolean;
  canUnbind: boolean;
  credentialChanged: (_active: boolean) => void;
  close: () => void;
  refresh: () => void;
}) {
  const { t } = useLocale();
  const [agentId] = useState(() => agent?.agent_id ?? crypto.randomUUID());
  const [issued, setIssued] =
    useState<Pick<Schema<"CloudAgentIssued">, "credential" | "mcp_url">>();
  const [step, setStep] = useState<1 | 2 | 3>(agent ? 3 : 1);
  const [leave, setLeave] = useState(false);
  const [pending, setPending] = useState(false);
  const [verified, setVerified] = useState<Schema<"CloudBinding">>();
  const [reissue, setReissue] = useState(false);
  const [removing, setRemoving] = useState(false);
  const slot = { ...scope, agent_id: agentId };
  const path = { org: scope.org, machine_id: connection.machine_id };
  const normalPath = {
    ...scope,
    machine: connection.machine_id,
    agent: agentId,
  };
  const bindingKey = [
    "cloud-binding",
    scope.org,
    connection.machine_id,
    scope.workspace,
    agentId,
  ] as const;
  const binding = useQuery({
    queryKey: bindingKey,
    enabled: !!agent,
    refetchOnWindowFocus: "always",
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudWork}/binding/{agent_id}`, {
          params: { path: slot },
          signal,
        }),
      ),
  });
  const catalog = useQuery({
    ...catalogOptions(path),
    enabled: !!agent || !!issued,
  });
  const update = useCatalogRefresh(path);
  const active = !!issued || !!agent?.credential_active;
  const effective = agent
    ? agent.credential_active && !issued
      ? binding.data
      : undefined
    : verified;

  const steps = [
    "cloud.configureMcp",
    "cloud.refreshCatalog",
    "cloud.bind",
  ] as const;
  const transitioning = pending || update.pending;
  function exit() {
    if (issued && !effective?.verified_at) setLeave(true);
    else close();
  }
  return (
    <>
      <Dialog
        title={agent?.name ?? t("cloud.registerAgent")}
        open
        close={exit}
        dismissible={!transitioning}
      >
        {!agent && effective?.verified_at ? (
          <div className="row spread">
            <Pill tone="success">{t("cloud.verified")}</Pill>
            <Button onClick={exit}>{t("common.done")}</Button>
          </div>
        ) : !agent && !issued ? (
          <VerifiedForm
            local={localOnly(modes)}
            label={t("cloud.issueCredential")}
            onPendingChange={setPending}
            onSubmit={async (data) => {
              const result = authorizedData(
                await api.POST(`${cloudWork}/agents`, {
                  params: { path: scope },
                  body: {
                    agent_id: agentId,
                    machine_id: connection.machine_id,
                    name: field(data, "name").trim(),
                    permissions: data.has("write")
                      ? ["read", "write"]
                      : ["read"],
                  },
                }),
              );
              setIssued(result);
              refresh();
            }}
          >
            {(locked) => (
              <fieldset className="operation-fieldset stack" disabled={locked}>
                <Field label={t("cloud.agentName")}>
                  <Input name="name" required />
                </Field>
                <SettingRow label={t("cloud.allowWrite")}>
                  <ToggleSwitch name="write" />
                </SettingRow>
              </fieldset>
            )}
          </VerifiedForm>
        ) : (
          <>
            {(issued || !agent) && (
              <nav aria-label={t("cloud.agentSetup")} className="cloud-steps">
                <ol>
                  {steps.map((label, index) => (
                    <li
                      key={label}
                      data-current={step === index + 1 || undefined}
                      aria-current={step === index + 1 ? "step" : undefined}
                    >
                      {index + 1}. {t(label)}
                    </li>
                  ))}
                </ol>
              </nav>
            )}
            {effective?.verified_at && (
              <div>
                <Pill tone="success">{t("cloud.verified")}</Pill>
              </div>
            )}
            {issued && step === 1 && (
              <>
                <p className="callout">{t("cloud.copyAgent")}</p>
                <div className="stack">
                  <strong>{t("cloud.agentCredential")}</strong>
                  <CodeBlock code={issued.credential} />
                  <strong>{t("cloud.mcpUrl")}</strong>
                  <CodeBlock code={issued.mcp_url} />
                </div>
                <Button variant="primary" onClick={() => setStep(2)}>
                  {t("cloud.toCatalog")}
                </Button>
              </>
            )}
            {step === 2 && (
              <div className="stack">
                <ErrorState error={update.error ?? catalog.error} />
                <div className="row cloud-row">
                  <Button
                    disabled={update.pending || !mayWrite}
                    onClick={() => void update.refresh()}
                  >
                    {update.pending
                      ? t("cloudAgents.refreshing")
                      : t("cloud.refreshCatalog")}
                  </Button>
                  <Button
                    variant="primary"
                    disabled={update.pending || !catalog.data?.catalog}
                    onClick={() => setStep(3)}
                  >
                    {t("cloud.toBinding")}
                  </Button>
                </div>
              </div>
            )}
            {step === 3 && (
              <>
                <ErrorState error={binding.error ?? catalog.error} />
                {binding.isFetching && !binding.data && (
                  <Skeleton label={t("cloud.loadingBinding")} />
                )}
                {effective?.verified_at && !mayWrite && effective.binding && (
                  <p>
                    {t("cloud.providerAgent")}{" "}
                    <bdi>{effective.binding.remote_agent_id}</bdi>
                  </p>
                )}
                {mayWrite && !active && (
                  <div className="stack">
                    <p className="callout">{t("cloud.issueAgainHelp")}</p>
                    <VerifiedForm
                      local={localOnly(modes)}
                      label={t("cloud.issueAgain")}
                      onPendingChange={setPending}
                      onSubmit={async () => {
                        const result = authorizedData(
                          await api.POST(machineCredential, {
                            params: { path: normalPath },
                          }),
                        );
                        setIssued({
                          credential: result.credential,
                          mcp_url: new URL("/api/mcp", location.origin).href,
                        });
                        setStep(1);
                        setReissue(false);
                        credentialChanged(true);
                        refresh();
                      }}
                    />
                  </div>
                )}
                {active &&
                  !catalog.data?.catalog &&
                  !catalog.isPending &&
                  mayWrite && (
                    <Button onClick={() => setStep(2)}>
                      {t("cloud.refreshCatalog")}
                    </Button>
                  )}
                {catalog.data?.catalog &&
                  (active || !mayWrite) &&
                  (!agent || binding.isFetched || issued) && (
                    <BindingEditor
                      key={`${agentId}:${effective?.binding_revision ?? 0}`}
                      path={slot}
                      catalog={catalog.data.catalog}
                      {...(effective ? { current: effective } : {})}
                      modes={modes}
                      editable={mayWrite && active}
                      done={(result) => {
                        if (agent) queryClient.setQueryData(bindingKey, result);
                        else setVerified(result);
                        setIssued(undefined);
                        refresh();
                      }}
                      pendingChange={setPending}
                    />
                  )}
                {agent && canCleanup && active && !issued && (
                  <div className="row cloud-row">
                    {canUnbind && effective?.verified_at && (
                      <Button
                        variant="quiet-danger"
                        disabled={transitioning}
                        onClick={() => setRemoving(true)}
                      >
                        {t("cloud.unbind")}
                      </Button>
                    )}
                    <Button
                      variant="quiet-danger"
                      disabled={transitioning}
                      onClick={() => setReissue(true)}
                    >
                      {t("cloud.revoke")}
                    </Button>
                  </div>
                )}
              </>
            )}
          </>
        )}
      </Dialog>
      {leave && (
        <ConfirmAction
          title={t("cloud.closeSetupTitle")}
          label={t("cloud.closeSetup")}
          detail={t("cloud.closeSetupWarning")}
          close={() => setLeave(false)}
          perform={async () => {
            setIssued(undefined);
            close();
          }}
        />
      )}
      {(removing || reissue) && (
        <ConfirmAction
          title={
            removing
              ? t("cloudAgents.unbindAgent")
              : t("cloudAgents.revokeAgentCredential")
          }
          label={removing ? t("cloud.unbind") : t("cloud.revoke")}
          detail={
            removing
              ? t("cloudAgents.unbindingRevokesTheAgentCredentialAndRequests")
              : t("cloudAgents.theCurrentCredentialImmediatelyLosesAccessYou")
          }
          close={() => {
            setRemoving(false);
            setReissue(false);
          }}
          perform={async () => {
            ensureOk(
              (removing
                ? await api.DELETE(`${cloudWork}/binding/{agent_id}`, {
                    params: { path: slot },
                  })
                : await api.DELETE(machineCredential, {
                    params: { path: normalPath },
                  })
              ).response,
            );
            credentialChanged(false);
            setRemoving(false);
            setReissue(false);
            void queryClient.resetQueries({
              queryKey: bindingKey,
              exact: true,
            });
            refresh();
          }}
        />
      )}
    </>
  );
}

export function CloudAgents({
  scope,
  connection,
  modes,
  canWrite,
  canCleanup,
  canUnbind,
}: {
  scope: Scope;
  connection: Connection;
  modes: AuthModes;
  canWrite: boolean;
  canCleanup: boolean;
  canUnbind: boolean;
}) {
  const { t } = useLocale();
  const path = { ...scope, machine: connection.machine_id };
  const listOptions = machineBindingOptions(path);
  const list = useQuery({ ...listOptions, refetchOnWindowFocus: "always" });
  const [dialog, setDialog] = useState<string>();
  const agents = list.data?.agents ?? [];
  const selected = agents.find((agent) => agent.agent_id === dialog);
  const registering = dialog === "register";
  const channel = useRef<BroadcastChannel | null>(null);
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const key = [scope.org, connection.machine_id, scope.workspace] as const;
    const updates = new BroadcastChannel(`owlspace:cloud:${key.join(":")}`);
    channel.current = updates;
    updates.onmessage = () => {
      void queryClient.invalidateQueries({
        queryKey: ["cloud-binding", ...key],
      });
      void queryClient.invalidateQueries({
        queryKey: machineBindingOptions({
          org: key[0],
          machine: key[1],
          workspace: key[2],
        }).queryKey,
      });
    };
    return () => {
      updates.close();
      channel.current = null;
    };
  }, [scope.org, scope.workspace, connection.machine_id]);
  const refresh = () => void list.refetch();
  const changed = () => {
    refresh();
    channel.current?.postMessage("changed");
  };
  return (
    <div className="stack cloud-detail">
      <div className="row spread cloud-row">
        <h3>
          {t("cloud.agents")} <small>{agents.length}</small>
        </h3>
        {canWrite && (
          <Button onClick={() => setDialog("register")}>
            {t("cloud.registerAgent")}
          </Button>
        )}
      </div>
      <ErrorState error={list.error} again={refresh} />
      {list.isPending && <Skeleton label={t("cloud.loadingAgents")} />}
      {list.data && agents.length === 0 && (
        <p className="muted">{t("cloud.noAgents")}</p>
      )}
      <ul className="operation-list">
        {agents.map((agent) => (
          <li key={agent.agent_id} className="row spread cloud-row">
            <span>
              <bdi>{agent.name}</bdi>{" "}
              {agent.credential_active ? "" : <Pill>{t("cloud.revoked")}</Pill>}
            </span>
            <Button size="sm" onClick={() => setDialog(agent.agent_id)}>
              {(canWrite && agent.owner_can_write) || canCleanup
                ? t("cloud.manageBinding")
                : t("cloud.viewBinding")}
            </Button>
          </li>
        ))}
      </ul>
      {(registering || selected) && (
        <SetupFlow
          key={dialog}
          scope={scope}
          connection={connection}
          modes={modes}
          {...(selected ? { agent: selected } : {})}
          mayWrite={canWrite && (registering || !!selected?.owner_can_write)}
          canCleanup={canCleanup}
          canUnbind={canUnbind}
          credentialChanged={(active) => {
            queryClient.setQueryData<Schema<"WorkspaceMachine">>(
              listOptions.queryKey,
              (current) =>
                current && {
                  ...current,
                  agents: current.agents.map((agent) =>
                    agent.agent_id === dialog
                      ? { ...agent, credential_active: active }
                      : agent,
                  ),
                },
            );
          }}
          close={() => setDialog(undefined)}
          refresh={changed}
        />
      )}
    </div>
  );
}

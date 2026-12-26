import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { useLocale } from "../../i18n/provider";
import { useLayoutEffect, useState, type ReactNode } from "react";
import { useQuery, useQueries } from "@tanstack/react-query";
import { cloudWork, machineCredential } from "../../api/cloud";
import { readable } from "../../api/workspace";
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
  FormActions,
  Input,
  Pill,
  Skeleton,
  Checkbox,
} from "../../components/ui";
import {
  authorizedData,
  ConfirmAction,
  Time,
  OperationForm,
} from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import { BindingEditor } from "./BindingEditor";
import { catalogOptions, useCatalogRefresh } from "./Catalog";

type Scope = { org: string; workspace: string };
type Agent = Schema<"AgentRegistration">;
export function cloudBindingOptions(
  scope: Scope,
  machine: string,
  agent: string,
) {
  return {
    queryKey: [
      "cloud-binding",
      scope.org,
      machine,
      scope.workspace,
      agent,
    ] as const,
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }: { signal: AbortSignal }) =>
      required(
        await api.GET(`${cloudWork}/binding/{agent_id}`, {
          params: { path: { ...scope, agent_id: agent } },
          signal,
        }),
      ),
  };
}

export function CloudAgentSetup({
  scope,
  machine,
  catalogAccess,
  canReadBinding,

  agent,
  mayWrite,
  canCleanup,
  canUnbind,
  credentialChanged,
  close,
  refresh,
  embed,
  onDialogState,
  nextSteps,
}: {
  scope: Scope;
  machine: string;
  catalogAccess: boolean;
  canReadBinding: boolean;

  agent?: Agent;
  mayWrite: boolean;
  canCleanup: boolean;
  canUnbind: boolean;
  credentialChanged: (_active: boolean) => void;
  close: () => void;
  refresh: () => void;
  embed?: (
    _content: ReactNode,
    _state: { close: () => void; locked: boolean },
  ) => ReactNode;
  nextSteps?: (_agentId: string) => ReactNode;
  onDialogState?: (_state: { close: () => void; locked: boolean }) => void;
}) {
  const { t } = useLocale();
  const [agentId] = useState(() => agent?.agent_id ?? crypto.randomUUID());
  const [candidate, setCandidate] = useState("");
  const [name, setName] = useState("");
  const [search, setSearch] = useState("");
  const [issued, setIssued] =
    useState<Pick<Schema<"CloudAgentIssued">, "credential" | "mcp_url">>();
  const [step, setStep] = useState<1 | 2 | 3>(agent ? 3 : 1);
  const [leave, setLeave] = useState(false);
  const [pending, setPending] = useState(false);
  const [verified, setVerified] = useState<Schema<"CloudBinding">>();
  const [reissue, setReissue] = useState(false);
  const [removing, setRemoving] = useState(false);
  const slot = { ...scope, agent_id: agentId };
  const path = { org: scope.org, machine_id: machine };
  const normalPath = {
    ...scope,
    machine: machine,
    agent: agentId,
  };
  const bindingOptions = cloudBindingOptions(scope, machine, agentId);
  const bindingKey = bindingOptions.queryKey;
  const binding = useQuery({
    ...bindingOptions,
    enabled: !!agent && canReadBinding,
    refetchOnWindowFocus: "always",
  });
  const bindingData = canReadBinding ? readable(binding) : undefined;
  const catalogQueries: ReturnType<typeof catalogOptions>[] = catalogAccess
    ? [catalogOptions(path)]
    : [];
  const [catalog] = useQueries({ queries: catalogQueries });
  const catalogData = catalog ? readable(catalog)?.catalog : undefined;
  const candidates = catalogData?.agents ?? [];
  const update = useCatalogRefresh(path);
  const active = !!issued || !!agent?.credential_active;
  const effective = agent
    ? agent.credential_active && !issued
      ? bindingData
      : undefined
    : verified;

  const steps = [
    "cloud.configureMcp",
    "cloud.refreshCatalog",
    "cloud.bind",
  ] as const;
  const transitioning = pending || update.pending;
  useNavigationLock(transitioning);
  useNavigationDraft(
    !!issued && !effective?.verified_at,
    "machine",
    "cloud.closeSetupWarning",
  );
  function exit() {
    if (issued && !effective?.verified_at) setLeave(true);
    else close();
  }
  const state = { close: exit, locked: transitioning };
  useLayoutEffect(() => {
    onDialogState?.(state);
  });
  const shown = candidates.filter((item) =>
    `${item.name || ""} ${item.id}`
      .toLocaleLowerCase()
      .includes(search.trim().toLocaleLowerCase()),
  );
  const catalogResponse = catalog ? readable(catalog) : undefined;
  const content = (
    <>
      {!agent && effective?.verified_at ? (
        <div className="row spread operation-wrap">
          <Pill tone="success">{t("cloud.verified")}</Pill>
          {nextSteps?.(effective.agent_id)}
          <FormActions>
            <Button onClick={exit}>{t("common.done")}</Button>
          </FormActions>
        </div>
      ) : !agent && !issued ? (
        <OperationForm
          label={t("agents.registerAgent")}
          onPendingChange={setPending}
          onSubmit={async (data) => {
            const result = authorizedData(
              await api.POST(`${cloudWork}/agents`, {
                params: { path: scope },
                body: {
                  agent_id: agentId,
                  machine_id: machine,
                  name: field(data, "name").trim(),
                  permissions: data.has("write") ? ["read", "write"] : ["read"],
                },
              }),
            );
            setIssued(result);
            refresh();
          }}
        >
          {(locked) => (
            <fieldset className="operation-fieldset stack" disabled={locked}>
              {catalogAccess && (
                <section className="stack agent-catalog-select">
                  <header className="row spread">
                    <small className="muted">
                      {catalogResponse?.refreshed_at ? (
                        <Time value={catalogResponse.refreshed_at} />
                      ) : (
                        t("cloud.catalogNotRefreshed")
                      )}
                    </small>
                    <Button
                      size="sm"
                      pending={update.pending}
                      disabled={locked}
                      onClick={() => void update.refresh()}
                    >
                      {t("cloud.refreshCatalog")}
                    </Button>
                  </header>
                  <ErrorState error={update.error ?? catalog?.error} />
                  <Input
                    controlSize="full"
                    aria-label={t("runtime.searchCatalog")}
                    placeholder={t("runtime.searchCatalog")}
                    value={search}
                    onChange={(event) => setSearch(event.currentTarget.value)}
                  />
                  {shown.length ? (
                    <div className="agent-catalog-candidates">
                      {shown.map((item) => (
                        <Button
                          key={item.id}
                          variant="quiet"
                          aria-pressed={candidate === item.id}
                          onClick={() => {
                            setCandidate(item.id);
                            setName(item.name || item.id);
                          }}
                        >
                          <bdi>{item.name || item.id}</bdi>
                        </Button>
                      ))}
                    </div>
                  ) : (
                    <small className="muted">{t("runtime.noCandidates")}</small>
                  )}
                </section>
              )}
              <Field label={t("cloud.agentName")}>
                <Input
                  controlSize="full"
                  name="name"
                  value={name}
                  onChange={(event) => setName(event.currentTarget.value)}
                  required
                />
              </Field>
              <label className="row scope-choice">
                <Checkbox name="write" /> {t("cloud.allowWrite")}
              </label>
            </fieldset>
          )}
        </OperationForm>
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
              <p className="muted">{t("cloud.configureMcpHelp")}</p>
              <FormActions>
                <Button variant="primary" onClick={() => setStep(2)}>
                  {t("cloud.toCatalog")}
                </Button>
              </FormActions>
            </>
          )}
          {step === 2 && (
            <div className="stack">
              <ErrorState error={update.error ?? catalog?.error} />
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
                  disabled={update.pending || !catalogData}
                  onClick={() => setStep(3)}
                >
                  {t("cloud.toBinding")}
                </Button>
              </div>
            </div>
          )}
          {step === 3 && (
            <>
              <ErrorState
                error={
                  (canReadBinding ? binding.error : undefined) ??
                  (catalogAccess ? catalog?.error : undefined)
                }
              />
              {canReadBinding && binding.isFetching && !bindingData && (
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
                  <OperationForm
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
                catalogAccess &&
                !catalogData &&
                !catalog?.isPending &&
                mayWrite && (
                  <Button onClick={() => setStep(2)}>
                    {t("cloud.refreshCatalog")}
                  </Button>
                )}
              {catalogAccess &&
                catalogData &&
                (active || !mayWrite) &&
                (!agent || bindingData || issued) && (
                  <BindingEditor
                    key={`${agentId}:${effective?.binding_revision ?? 0}`}
                    path={slot}
                    catalog={catalogData}
                    initialCandidate={candidate}
                    {...(effective ? { current: effective } : {})}

                    editable={mayWrite && active}
                    done={(result) => {
                      if (!agent) setVerified(result);
                      else if (canReadBinding)
                        queryClient.setQueryData(bindingKey, result);
                      setIssued(undefined);
                      refresh();
                    }}
                    pendingChange={setPending}
                  />
                )}
              {agent && canCleanup && active && !issued && (
                <section className="stack agent-access-actions">
                  <h3>{t("agents.agentAccess")}</h3>
                  <div className="row cloud-row">
                    {canUnbind && effective?.verified_at && (
                      <Button
                        variant="secondary"
                        size="sm"
                        disabled={transitioning}
                        onClick={() => setRemoving(true)}
                      >
                        {t("cloud.unbind")}
                      </Button>
                    )}
                    <Button
                      variant="danger"
                      size="sm"
                      disabled={transitioning}
                      onClick={() => setReissue(true)}
                    >
                      {t("cloud.revoke")}
                    </Button>
                  </div>
                </section>
              )}
            </>
          )}
        </>
      )}
    </>
  );
  return (
    <>
      {embed ? (
        embed(content, {
          ...state,
          locked: transitioning || !!issued || !!verified,
        })
      ) : (
        <Dialog
          title={agent?.name ?? t("cloud.registerAgent")}
          open
          close={exit}
          dismissible={!transitioning}
        >
          {content}
        </Dialog>
      )}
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

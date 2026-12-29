import { useQuery } from "@tanstack/react-query";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  api,
  required,
  scopedSessionProof,
  useScopeGeneration,
  useSession,
  type Schema,
  type SessionProof,
} from "../../api/session";
import { openDm, refreshDiscussions } from "../../api/discussions";
import { accessLost, readable } from "../../api/workspace";
import {
  Button,
  Checkbox,
  ErrorState,
  Field,
  Icon,
  Input,
} from "../../components/ui";
import { authorizedData } from "../../components/ui/Operations";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import {
  AgentDirectoryMode,
  AgentOptionEditor,
  AgentProjectPicker,
  defaultOptions,
  preferenceKey,
  previousOptions,
  rememberOptions,
  resolveSetupProject,
  runtimeDirectorySupported,
  useSetupProjects,
  validOptions,
  type DirectoryMode,
  type OptionDraft,
  type ProjectDraft,
  type ProjectReceipts,
} from "./AgentSetupFields";
import { agentRuntimeIcon, runtimeName, type BindingPath } from "./Runtime";
import {
  agentPermissions,
  autoConnectStage,
  canAutoConnect,
  isAutoHarness,
  type AutoHarness,
} from "./auto-connect";

type Detected = {
  harness: string;
  version?: string | null;
  available_channels?: readonly string[];
};
type Permission = Schema<"AgentPermission">;
type Submission = {
  id: string;
  name: string;
  harness: AutoHarness;
  permissions: Permission[];
  intent?: string;
  renewalOf?: string | undefined;
  defaultProject?: string | null;
  config?: Schema<"AgentRuntimeConfig">;
};

type Draft = {
  id: string;
  intent: string;
  renewalOf?: string | undefined;
  harness: AutoHarness;
  channel: string;
  name: string;
  permissions: Permission[];
  project?: ProjectDraft;
  mode: DirectoryMode;
  options: OptionDraft;
  progress: "draft" | "skipped" | "posting" | "issued" | "failed";
  expiresAt?: string;
};

type Wizard = { drafts: Draft[]; step: number };
type Change =
  | { type: "begin"; drafts: Draft[] }
  | { type: "update"; id: string; patch: Partial<Draft> }
  | { type: "advance"; id: string; progress: "posting" | "skipped" };

function wizard(state: Wizard, action: Change): Wizard {
  if (action.type === "begin") return { drafts: action.drafts, step: 0 };
  if (action.type === "advance" && state.drafts[state.step]?.id !== action.id)
    return state;
  return {
    step: state.step + Number(action.type === "advance"),
    drafts: state.drafts.map((draft) =>
      draft.id !== action.id
        ? draft
        : {
            ...draft,
            ...(action.type === "update"
              ? action.patch
              : { progress: action.progress }),
          },
    ),
  };
}

export function requestAutoConnect(
  path: BindingPath,
  submission: Submission,
  headers?: Record<string, string>,
) {
  const {
    id,
    name,
    permissions,
    harness,
    intent,
    renewalOf,
    defaultProject,
    config,
  } = submission;
  return api
    .POST(
      "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/auto-connect",
      {
        params: { path },
        ...(headers && { headers }),
        body: {
          agent: { agent_id: id, name, permissions },
          harness,
          ...(intent && { intent_id: intent }),
          ...(renewalOf && { renewal_of: renewalOf }),
          ...(defaultProject !== undefined && {
            default_project_id: defaultProject,
          }),
          ...(config && { runtime_config: config }),
        },
      },
    )
    .then(authorizedData);
}

type Props = {
  path: BindingPath;
  detected: readonly Detected[];
  owned: boolean;
  attached: boolean;
  ensureAttached: (_proof: SessionProof) => Promise<void>;
  refresh: () => unknown;
  onConversation?: ((_channel: string) => void) | undefined;
  agentManagementHref?: ((_agent: string) => string) | undefined;
  onLock?: (_locked: boolean) => void;
  secondary?: ReactNode;
  afterEnrollment?: boolean;
};

export function AutoConnectPicker(props: Props) {
  const generation = useScopeGeneration(props.path);
  const account = useSession().data?.account_id ?? "";
  const { org, workspace, machine } = props.path;
  return (
    <Picker
      key={JSON.stringify([account, org, workspace, machine, generation])}
      account={account}
      generation={generation}
      {...props}
    />
  );
}

function Picker({
  path,
  owned,
  attached,
  detected,
  ensureAttached,
  refresh,
  onConversation,
  agentManagementHref,
  onLock,
  secondary,
  afterEnrollment,
  account,
  generation,
}: Props & { account: string; generation: number }) {
  const { t } = useLocale();
  const key = useId();
  const [checked, setChecked] = useState<Record<string, boolean>>({});
  const [state, dispatch] = useReducer(wizard, { drafts: [], step: -1 });
  const [locallyAttached, setLocallyAttached] = useState(false);
  const attach = useAction();
  const conversation = useAction();
  const receipts = useRef<ProjectReceipts>(new Map());
  const inFlight = useRef(new Set<string>());
  const liveSeen = useRef(new Set<string>());
  const mounted = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const [expiryTick, setExpiryTick] = useState(0);
  const scope = { org: path.org, workspace: path.workspace };
  const selected = detected.filter(
    ({ harness }) =>
      checked[harness] !== false && canAutoConnect(owned, harness),
  );
  const active = state.drafts[state.step];
  const started = state.step >= 0;
  const complete = started && state.step >= state.drafts.length;
  const connected = attached || locallyAttached;
  const locked =
    attach.pending ||
    conversation.pending ||
    state.drafts.some(({ progress }) => progress === "posting");
  const { workspace, report } = useSetupProjects(path, connected && owned);
  const binding = useQuery<Schema<"WorkspaceMachine">>({
    queryKey: ["machine-binding", path, "agent-stepper", generation, key],
    meta: { clearOnAccessLoss: true },
    enabled:
      owned &&
      connected &&
      state.drafts.some(
        ({ progress }) => progress === "issued" || progress === "failed",
      ),
    staleTime: 0,
    gcTime: 0,
    refetchInterval: (query) =>
      state.drafts.some(
        ({ id, progress }) =>
          progress === "issued" &&
          !query.state.data?.agents?.some(
            (agent) =>
              agent.agent_id === id &&
              agent.credential_active &&
              agent.observed_runtime_state,
          ),
      )
        ? 1800
        : false,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
          { params: { path }, signal },
        ),
      ),
  });
  const snapshot = readable(binding);
  useEffect(() => {
    for (const agent of snapshot?.agents ?? [])
      if (agent.credential_active) liveSeen.current.add(agent.agent_id);
  }, [snapshot]);
  const now = Date.now();
  const nextExpiry = Math.min(
    ...state.drafts.flatMap(({ expiresAt }) =>
      expiresAt && Date.parse(expiresAt) > now ? [Date.parse(expiresAt)] : [],
    ),
  );
  useEffect(() => {
    if (!Number.isFinite(nextExpiry)) return;
    const timer = setTimeout(
      () => setExpiryTick((prior) => prior + 1),
      Math.max(1, nextExpiry - Date.now() + 1),
    );
    return () => clearTimeout(timer);
  }, [nextExpiry, expiryTick]);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    onLock?.(locked);
  }, [locked, onLock]);
  useEffect(() => {
    if (state.step >= 0) heading.current?.focus();
  }, [state.step]);

  function begin() {
    void attach.run(async () => {
      const proof = await scopedSessionProof(scope);
      await ensureAttached(proof);
      proof();
      if (!mounted.current) return;
      setLocallyAttached(true);
      dispatch({
        type: "begin",
        drafts: selected.flatMap(({ harness, available_channels }) => {
          if (!isAutoHarness(harness)) return [];
          const channel = available_channels?.[0] ?? "";
          return [
            {
              id: crypto.randomUUID(),
              intent: crypto.randomUUID(),
              harness,
              channel,
              name: runtimeName(harness),
              permissions: agentPermissions.map(({ value }) => value),
              mode: "direct",
              progress: "draft",
              options: account
                ? previousOptions(
                    preferenceKey(account, path, harness, channel),
                    harness,
                  )
                : defaultOptions,
            },
          ];
        }),
      });
    });
  }
  function update(id: string, patch: Partial<Draft>) {
    dispatch({ type: "update", id, patch });
  }

  async function add(draft: Draft, advance: boolean) {
    if (
      !draft.project ||
      inFlight.current.has(draft.id) ||
      !validOptions(draft.options)
    )
      return;
    inFlight.current.add(draft.id);
    const renewing =
      !advance &&
      draft.progress === "issued" &&
      draft.expiresAt &&
      Date.parse(draft.expiresAt) <= Date.now();
    const intent = renewing ? crypto.randomUUID() : draft.intent;
    const renewalOf = renewing ? draft.intent : draft.renewalOf;
    if (advance)
      dispatch({ type: "advance", id: draft.id, progress: "posting" });
    else update(draft.id, { progress: "posting", intent, renewalOf });
    try {
      const proof = await scopedSessionProof(scope);
      const project = await resolveSetupProject(
        path,
        draft.project,
        proof,
        receipts.current,
        workspace?.projects ?? [],
        report,
      );
      proof();
      const options = {
        model: draft.options.model.trim(),
        reasoning_effort: draft.options.reasoning_effort.trim(),
        acp_config_options: draft.options.acp_config_options,
      };
      const issued = await requestAutoConnect(
        path,
        {
          id: draft.id,
          intent,
          renewalOf,
          harness: draft.harness,
          name: draft.name.trim(),
          permissions: draft.permissions,
          defaultProject: project,
          config: {
            ...options,
            model: options.model || null,
            reasoning_effort: options.reasoning_effort || null,
            channel: draft.channel || null,
            ...(draft.mode === "isolated" && {
              workspace_directory_mode: draft.mode,
            }),
          },
        },
        proof(),
      );
      proof();
      if (account)
        rememberOptions(
          preferenceKey(account, path, draft.harness, draft.channel),
          options,
        );
      update(draft.id, { progress: "issued", expiresAt: issued.expires_at });
      void binding.refetch();
    } catch {
      update(draft.id, { progress: "failed" });
    } finally {
      inFlight.current.delete(draft.id);
      void refresh();
    }
  }

  function startDm(id: string) {
    void conversation.run(async () => {
      const proof = await scopedSessionProof(scope);
      const channel = await openDm(scope, "agent", id, proof());
      proof();
      void refreshDiscussions(scope);
      if (mounted.current) onConversation?.(channel.id);
    });
  }

  const prefix = afterEnrollment ? 2 : 1;
  const total = prefix + (started ? state.drafts.length : selected.length) + 1;
  const position = started ? prefix + state.step + 1 : prefix;
  return (
    <div className="stack auto-connect-picker agent-setup-wizard">
      <div className="agent-setup-meter">
        <small>{t("agentSetup.step", { step: position, total })}</small>
        <progress
          aria-label={t("agentSetup.step", { step: position, total })}
          value={position}
          max={total}
        />
      </div>
      {!started && (
        <>
          <h3>{t("onboarding.detectedRuntimes")}</h3>
          {detected.length ? (
            <ul className="agent-setup-select-list">
              {detected.map(({ harness, version }) => {
                const eligible = canAutoConnect(owned, harness);
                const { image, mono } = agentRuntimeIcon(harness);
                return (
                  <li key={harness}>
                    <label className="agent-setup-choice">
                      <Checkbox
                        checked={eligible && checked[harness] !== false}
                        disabled={!eligible || attach.pending}
                        onChange={(event) => {
                          const next = event.currentTarget.checked;
                          setChecked((prior) => ({
                            ...prior,
                            [harness]: next,
                          }));
                        }}
                      />
                      {image ? (
                        <img
                          className={
                            mono
                              ? "auto-connect-icon auto-connect-icon--mono"
                              : "auto-connect-icon"
                          }
                          src={image}
                          alt=""
                        />
                      ) : (
                        <Icon name="bot" />
                      )}
                      <span>
                        <strong>{runtimeName(harness)}</strong>
                        {!eligible ? (
                          <small>{t("onboarding.manualOnly")}</small>
                        ) : (
                          version && (
                            <small>
                              <bdi>{version}</bdi>
                            </small>
                          )
                        )}
                      </span>
                    </label>
                  </li>
                );
              })}
            </ul>
          ) : (
            <p className="muted">{t("onboarding.noRuntimes")}</p>
          )}
          <div className="row operation-wrap">
            {(selected.length > 0 || !connected) && (
              <Button
                variant="primary"
                pending={attach.pending}
                onClick={begin}
              >
                {t(
                  selected.length
                    ? "agentSetup.configureSelected"
                    : "onboarding.attachOnly",
                  { count: selected.length },
                )}
              </Button>
            )}
            {secondary}
          </div>
          <ErrorState error={attach.error} />
        </>
      )}
      {active && (
        <div key={active.id} className="stack">
          <h3 ref={heading} tabIndex={-1}>
            {t("agentSetup.configureHeading", {
              index: state.step + 1,
              count: state.drafts.length,
              runtime: runtimeName(active.harness),
            })}
          </h3>
          <Field
            label={t("onboarding.agentName", {
              runtime: runtimeName(active.harness),
            })}
          >
            <Input
              controlSize="full"
              maxLength={128}
              value={active.name}
              onChange={(event) =>
                update(active.id, { name: event.currentTarget.value })
              }
            />
          </Field>
          <details className="agent-setup-group">
            <summary>
              {t("agents.agentPermissions")}{" "}
              <small>
                {active.permissions.length}/{agentPermissions.length}
              </small>
            </summary>
            <div className="agent-permission-grid">
              {agentPermissions.map(({ value, label }) => (
                <label className="row" key={value}>
                  <Checkbox
                    checked={active.permissions.includes(value)}
                    onChange={(event) =>
                      update(active.id, {
                        permissions: event.currentTarget.checked
                          ? [...active.permissions, value]
                          : active.permissions.filter(
                              (permission) => permission !== value,
                            ),
                      })
                    }
                  />
                  {t(label)}
                </label>
              ))}
            </div>
          </details>
          <AgentProjectPicker
            path={path}
            attached={connected}
            harness={active.harness}
            value={active.project}
            onChange={(project) => update(active.id, { project })}
          />
          {runtimeDirectorySupported(active.harness, active.channel) && (
            <AgentDirectoryMode
              mode={active.mode}
              onChange={(mode) => update(active.id, { mode })}
            />
          )}
          <AgentOptionEditor
            path={path}
            harness={active.harness}
            channel={active.channel}
            value={active.options}
            onChange={(options) => update(active.id, { options })}
            canRefresh={owned && connected}
            canEditExtras={owned}
          />
          <div className="row operation-wrap agent-setup-actions">
            <Button
              variant="primary"
              disabled={
                !active.name.trim() ||
                !active.project ||
                !validOptions(active.options)
              }
              onClick={() => void add(active, true)}
            >
              {t("agentSetup.addContinue")}
            </Button>
            <Button
              variant="quiet"
              onClick={() =>
                dispatch({
                  type: "advance",
                  id: active.id,
                  progress: "skipped",
                })
              }
            >
              {t("agentSetup.skipAgent")}
            </Button>
          </div>
        </div>
      )}
      {complete && (
        <>
          <h3 ref={heading} tabIndex={-1}>
            {t("agentSetup.summary")}
          </h3>
          <ul
            className="auto-connect-list agent-setup-results"
            aria-live="polite"
          >
            {state.drafts.map((draft) => {
              const live = snapshot?.agents?.find(
                ({ agent_id }) => agent_id === draft.id,
              );
              const stage =
                draft.progress === "skipped"
                  ? "skipped"
                  : accessLost(binding.error)
                    ? "accessLost"
                    : draft.progress === "posting"
                      ? "waiting"
                      : autoConnectStage(
                          draft.harness,
                          live,
                          draft.expiresAt,
                          draft.progress === "failed" ||
                            (!!snapshot &&
                              liveSeen.current.has(draft.id) &&
                              !live?.credential_active),
                          now,
                        );
              const management =
                live?.credential_active && agentManagementHref?.(draft.id);
              const options = [
                draft.options.model,
                draft.options.reasoning_effort,
                ...Object.entries(draft.options.acp_config_options).map(
                  ([id, value]) => `${id}: ${value}`,
                ),
              ].filter(Boolean);
              return (
                <li className="agent-setup-result" key={draft.id}>
                  <div className="row spread operation-wrap">
                    <strong>
                      <bdi>{draft.name}</bdi>
                    </strong>
                    <small
                      className={
                        stage === "ready" ? "agent-setup-ready" : "muted"
                      }
                    >
                      {t(
                        stage === "skipped"
                          ? "agentSetup.skipped"
                          : `onboarding.agentStage.${stage}`,
                      )}
                    </small>
                  </div>
                  {stage !== "skipped" && (
                    <div className="stack agent-setup-result-meta">
                      <small>
                        {t("agentSetup.workingProject")}:{" "}
                        <bdi>
                          {draft.project?.kind === "inherit"
                            ? t("agentSetup.inheritProject")
                            : draft.project?.name}
                        </bdi>
                      </small>
                      <small>
                        {t("agentSetup.runtimeOptions")}:{" "}
                        <bdi>
                          {options.join(" · ") || t("agentSetup.followDefault")}
                        </bdi>
                      </small>
                    </div>
                  )}
                  <div className="row operation-wrap">
                    {stage === "ready" && onConversation && (
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={conversation.pending}
                        onClick={() => startDm(draft.id)}
                      >
                        {t("onboarding.startConversation")}
                      </Button>
                    )}
                    {stage === "failed" && (
                      <Button size="sm" onClick={() => void add(draft, false)}>
                        {t("common.retry")}
                      </Button>
                    )}
                    {management && (
                      <a
                        className="button button--quiet button--sm"
                        href={management}
                      >
                        {t("agents.agentDetails")}
                      </a>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
          {state.drafts.length === 0 && (
            <p className="muted">{t("agentSetup.attachedOnly")}</p>
          )}
          <ErrorState error={binding.error ?? conversation.error} polite />
        </>
      )}
    </div>
  );
}

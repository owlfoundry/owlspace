import { useQuery } from "@tanstack/react-query";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  api,
  required,
  scopedSessionProof,
  type SessionProof,
  useScopeGeneration,
  type Schema,
} from "../../api/session";
import { channelApi, openDm, refreshDiscussions } from "../../api/discussions";
import { accessLost, readable } from "../../api/workspace";
import { Button, Checkbox, ErrorState, Icon, Input } from "../../components/ui";
import { OnboardingProjectRow } from "../../components/OnboardingProjectRow";
import {
  setProjectIfUnset,
  type ProjectChoice,
} from "../../components/onboarding-project";
import { authorizedData } from "../../components/ui/Operations";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { agentRuntimeIcon, runtimeName, type BindingPath } from "./Runtime";
import {
  agentPermissions,
  autoConnectStage,
  canAutoConnect,
  connectSelection,
  isAutoHarness,
  type AutoHarness,
} from "./auto-connect";

type Detected = { harness: string; version?: string | null };
type Permission = Schema<"AgentPermission">;
type Submission = {
  id: string;
  name: string;
  harness: AutoHarness;
  permissions: Permission[];
};
type Progress = {
  submission: Submission;
  posting: boolean;
  expiresAt?: string;
  failed?: boolean;
};

export function requestAutoConnect(
  path: BindingPath,
  submission: Submission,
  headers?: Record<string, string>,
) {
  const { id, name, permissions, harness } = submission;
  return api
    .POST(
      "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/auto-connect",
      {
        params: { path },
        ...(headers && { headers }),
        body: { agent: { agent_id: id, name, permissions }, harness },
      },
    )
    .then(authorizedData);
}

async function startConversation(
  path: BindingPath,
  agent: string,
  project?: ProjectChoice,
) {
  const scope = { org: path.org, workspace: path.workspace };
  const proof = await scopedSessionProof(scope);
  const opened = await openDm(scope, "agent", agent, proof());
  proof();
  const channelPath = { ...scope, channel: opened.id };
  try {
    if (project) {
      const latest = required(
        await api.GET(channelApi, { params: { path: channelPath } }),
      );
      await setProjectIfUnset(latest, project.project_id, async (body) =>
        required(
          await api.PATCH(channelApi, {
            params: { path: channelPath },
            body,
            headers: proof(),
          }),
        ),
      );
    }
  } finally {
    void refreshDiscussions(scope);
  }
  proof();
  return opened.id;
}

export function AutoConnectPicker({
  path,
  detected,
  owned,
  attached,
  ensureAttached,
  refresh,
  onConversation,
  agentManagementHref,
  onLock,
  secondary,
}: {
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
}) {
  const { t } = useLocale();
  const attemptKey = useId();
  const generation = useScopeGeneration(path);
  const [checked, setChecked] = useState<Record<string, boolean>>({});
  const [names, setNames] = useState<Record<string, string>>({});
  const [permissions, setPermissions] = useState<Permission[]>(() =>
    agentPermissions.map(({ value }) => value),
  );
  const [rows, setRows] = useState<Record<string, Progress>>({});
  const [project, setProject] = useState<ProjectChoice>();
  const observedActive = useRef(new Set<string>());
  const batch = useAction();
  const open = useAction();
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const attempts = Object.values(rows);
  const posting = batch.pending || attempts.some((row) => row.posting);
  const binding = useQuery({
    queryKey: [
      "machine-binding",
      path,
      "auto-onboarding",
      attemptKey,
      generation,
    ],
    meta: { clearOnAccessLoss: true },
    enabled: owned && attached && attempts.some((row) => !row.posting),
    staleTime: 0,
    gcTime: 0,
    refetchInterval: 1800,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(
          "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}",
          { params: { path }, signal },
        ),
      ),
  });
  const snapshot = binding.isError ? undefined : readable(binding);
  useEffect(() => {
    for (const agent of snapshot?.agents ?? []) {
      if (agent.credential_active) observedActive.current.add(agent.agent_id);
    }
  }, [snapshot]);
  const [expiryTick, wakeAtExpiry] = useState(0);
  const now = Date.now();
  const nextExpiry = Math.min(
    ...attempts.flatMap(({ expiresAt, posting, submission }) => {
      const expires = expiresAt ? Date.parse(expiresAt) : NaN;
      return !posting &&
        expires > now &&
        !snapshot?.agents.some(
          (agent) =>
            agent.agent_id === submission.id && agent.credential_active,
        )
        ? [expires]
        : [];
    }),
  );
  useEffect(() => {
    if (!Number.isFinite(nextExpiry)) return;
    const timer = setTimeout(
      () => wakeAtExpiry((prior) => prior + 1),
      Math.min(2_147_483_647, Math.max(1, nextExpiry - Date.now() + 1)),
    );
    return () => clearTimeout(timer);
  }, [nextExpiry, expiryTick]);
  const scope = { org: path.org, workspace: path.workspace };
  const drafts = detected.filter(({ harness }) => !rows[harness]);
  const supported = drafts.filter(({ harness }) =>
    canAutoConnect(owned, harness),
  );
  const candidates = supported.flatMap(({ harness }) => {
    if (!isAutoHarness(harness) || checked[harness] === false) return [];
    return [{ harness, name: (names[harness] ?? runtimeName(harness)).trim() }];
  });
  const locked = posting || open.pending;
  useLayoutEffect(() => {
    onLock?.(locked);
  }, [locked, onLock]);

  async function connect(submission: Submission, existingProof?: SessionProof) {
    const { harness } = submission;
    setRows((prior) => ({
      ...prior,
      [harness]: { submission, posting: true },
    }));
    try {
      const proof = existingProof ?? (await scopedSessionProof(scope));
      const { expires_at } = await requestAutoConnect(
        path,
        submission,
        proof(),
      );
      proof();
      observedActive.current.delete(submission.id);
      setRows((prior) => ({
        ...prior,
        [harness]: { submission, posting: false, expiresAt: expires_at },
      }));
    } catch {
      setRows((prior) => ({
        ...prior,
        [harness]: { submission, posting: false, failed: true },
      }));
    } finally {
      void refresh();
    }
  }
  function issue() {
    void batch.run(async () => {
      const proof = await scopedSessionProof(scope);
      await connectSelection(
        candidates,
        () => ensureAttached(proof),
        async (candidate) =>
          connect(
            { ...candidate, id: crypto.randomUUID(), permissions },
            proof,
          ),
      );
    });
  }
  function openAgent(id: string, choice?: ProjectChoice) {
    void open.run(async () => {
      const channel = await startConversation(path, id, choice);
      if (mounted.current) onConversation?.(channel);
    });
  }

  return (
    <div className="stack auto-connect-picker">
      {(drafts.length > 0 || detected.length === 0) && (
        <h3>{t("onboarding.detectedRuntimes")}</h3>
      )}
      {drafts.length ? (
        <ul className="auto-connect-list">
          {drafts.map(({ harness, version }) => {
            const eligible = canAutoConnect(owned, harness);
            const name = names[harness] ?? runtimeName(harness);
            const { image, mono } = agentRuntimeIcon(harness);
            return (
              <li key={harness} className="auto-connect-runtime">
                <label className="row auto-connect-runtime-label">
                  <Checkbox
                    checked={eligible && checked[harness] !== false}
                    disabled={!eligible || locked}
                    onChange={(event) => {
                      const checked = event.currentTarget.checked;
                      setChecked((prior) => ({ ...prior, [harness]: checked }));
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
                  <strong>{runtimeName(harness)}</strong>
                  {version && (
                    <code className="muted">
                      <bdi>{version}</bdi>
                    </code>
                  )}
                </label>
                {eligible ? (
                  <Input
                    aria-label={t("onboarding.agentName", {
                      runtime: runtimeName(harness),
                    })}
                    controlSize="full"
                    maxLength={128}
                    value={name}
                    disabled={locked || checked[harness] === false}
                    onChange={(event) => {
                      const name = event.currentTarget.value;
                      setNames((prior) => ({ ...prior, [harness]: name }));
                    }}
                  />
                ) : (
                  <small className="muted">{t("onboarding.manualOnly")}</small>
                )}
              </li>
            );
          })}
        </ul>
      ) : detected.length === 0 ? (
        <p className="muted">{t("onboarding.noRuntimes")}</p>
      ) : null}
      {supported.length > 0 && (
        <fieldset
          className="scope-choices agent-permission-choices"
          disabled={locked || candidates.length === 0}
        >
          <legend>{t("agents.agentPermissions")}</legend>
          <div className="agent-permission-grid">
            {agentPermissions.map(({ value, label }) => (
              <label className="row scope-choice" key={value}>
                <Checkbox
                  name="permissions"
                  value={value}
                  checked={permissions.includes(value)}
                  onChange={(event) => {
                    const checked = event.currentTarget.checked;
                    setPermissions((prior) =>
                      checked
                        ? [...prior, value]
                        : prior.filter((permission) => permission !== value),
                    );
                  }}
                />
                {t(label)}
              </label>
            ))}
          </div>
        </fieldset>
      )}
      <div className="row operation-wrap">
        {(candidates.length > 0 || (!attached && !attempts.length)) && (
          <Button
            variant="primary"
            disabled={locked || candidates.some(({ name }) => !name)}
            pending={batch.pending}
            onClick={issue}
          >
            {candidates.length === 0
              ? t("onboarding.attachOnly")
              : t(
                  attached
                    ? candidates.length === 1
                      ? "onboarding.addAgent"
                      : "onboarding.addAgents"
                    : candidates.length === 1
                      ? "onboarding.attachAddAgent"
                      : "onboarding.attachAddAgents",
                  { count: candidates.length },
                )}
          </Button>
        )}
        {secondary}
      </div>
      <ErrorState error={batch.error} />
      {owned && (
        <OnboardingProjectRow
          key={generation}
          scope={scope}
          machine={path.machine}
          attached={attached}
          canWrite
          selected={project}
          onUse={(choice) => setProject(choice)}
        />
      )}
      {attempts.length > 0 && (
        <ul className="auto-connect-list" aria-live="polite">
          {attempts.map((row) => {
            const { id, harness, name } = row.submission;
            const live = snapshot?.agents.find(
              (agent) => agent.agent_id === id,
            );
            const stage = accessLost(binding.error)
              ? "accessLost"
              : row.posting
                ? "waiting"
                : autoConnectStage(
                    harness,
                    live,
                    row.expiresAt,
                    row.failed === true ||
                      (!!snapshot &&
                        observedActive.current.has(id) &&
                        !live?.credential_active),
                    now,
                  );
            const management =
              live?.credential_active &&
              (stage === "configuring" || stage === "limited")
                ? agentManagementHref?.(id)
                : undefined;
            return (
              <li
                className="auto-connect-progress row spread operation-wrap"
                key={id}
              >
                <strong>
                  <bdi>{name}</bdi>
                </strong>
                {stage === "ready" && onConversation ? (
                  <div className="row operation-wrap">
                    {project && (
                      <Button
                        size="sm"
                        variant="primary"
                        disabled={locked}
                        onClick={() => openAgent(id, project)}
                      >
                        {t("onboarding.startWith", { name: project.name })}
                      </Button>
                    )}
                    <Button
                      size="sm"
                      variant={project ? "quiet" : "primary"}
                      disabled={locked}
                      onClick={() => openAgent(id)}
                    >
                      {t("onboarding.startConversation")}
                    </Button>
                  </div>
                ) : (
                  <div className="row operation-wrap">
                    <small className="muted">
                      {t(`onboarding.agentStage.${stage}`)}
                    </small>
                    {management && (
                      <a
                        className="button button--quiet button--sm"
                        href={management}
                        target="_blank"
                        rel="noreferrer"
                      >
                        {t("agents.agentDetails")}
                      </a>
                    )}
                    {stage === "failed" && (
                      <Button
                        size="sm"
                        variant="quiet"
                        disabled={locked}
                        onClick={() => void connect(row.submission)}
                      >
                        {t("common.retry")}
                      </Button>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {attempts.length > 0 && <ErrorState error={binding.error} polite />}
      <ErrorState error={open.error} />
    </div>
  );
}

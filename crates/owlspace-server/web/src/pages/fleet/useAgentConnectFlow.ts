import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import {
  machineBindingOptions,
  type AgentPath,
  type BindingPath,
} from "../../api/fleet";
import { accountKey, workspaceKey } from "../../api/query-keys";
import { api, queryClient, type Schema } from "../../api/session";
import { accessLost, readable } from "../../api/workspace";
import { authorizedData } from "../../components/ui/Operations";
import { useAction } from "../../components/ui/action";
import { useNavigationDraft } from "../../components/ui/navigation-lock";
import type { AutoHarness } from "./auto-connect";
import {
  deriveAgentOnboardingState,
  startVisibilityPolling,
} from "./onboarding-state";

let nextConnectAttemptId = 1;
function createConnectAttemptId() {
  return nextConnectAttemptId++;
}

export type IssuedConnection = {
  attemptId: number;
  path: AgentPath;
  code: string | undefined;
  autoHarness?: AutoHarness;
  autoAgentName?: string;
  expiresAt: string;
  harness: string;
  channel: string;
  // Ephemeral record of the checkboxes submitted in this RegisterAgent wizard,
  // used solely to sharpen explanatory copy when consistent with server state.
  submittedPermissions?: readonly Schema<"AgentPermission">[] | undefined;
};

export type NewConnection = Omit<IssuedConnection, "attemptId">;

function useAgentConnectionStatus(
  reveal: IssuedConnection | undefined,
  clearCode: (_attemptId: number) => void,
  refresh: () => unknown,
) {
  const bindingPath: BindingPath = reveal
    ? {
        org: reveal.path.org,
        workspace: reveal.path.workspace,
        machine: reveal.path.machine,
      }
    : { org: "", workspace: "", machine: "" };
  const attemptId = reveal?.attemptId;
  const agentId = reveal?.path.agent ?? "";
  // A non-secret attempt ID keeps cached credentials or a previous response
  // from scrubbing a freshly issued code.
  const attemptQueryKey = reveal
    ? workspaceKey(bindingPath, "machine-binding", "connect-attempt", {
        machineId: bindingPath.machine,
        agentId,
        attemptId: reveal.attemptId,
      })
    : accountKey("machine-binding-idle", "disabled");
  const binding = useQuery({
    ...machineBindingOptions(bindingPath),
    queryKey: attemptQueryKey,
    enabled: Boolean(reveal),
    staleTime: 0,
    gcTime: 0,
    refetchOnWindowFocus: false,
  });

  useEffect(() => {
    if (!reveal) return;
    const key = workspaceKey(
      reveal.path,
      "machine-binding",
      "connect-attempt",
      {
        machineId: reveal.path.machine,
        agentId: reveal.path.agent,
        attemptId: reveal.attemptId,
      },
    );
    return () => {
      void queryClient.cancelQueries({ queryKey: key, exact: true });
      queryClient.removeQueries({ queryKey: key, exact: true });
    };
  }, [
    reveal?.attemptId,
    reveal?.path.org,
    reveal?.path.workspace,
    reveal?.path.machine,
    reveal?.path.agent,
  ]);

  const bindingSnapshot =
    reveal && binding.dataUpdatedAt > 0 ? readable(binding) : undefined;
  const bindingLoaded = bindingSnapshot !== undefined;
  const agent = bindingSnapshot?.agents.find(
    (row) => row.agent_id === reveal?.path.agent,
  );
  const [expiredAttempt, setExpiredAttempt] = useState<number>();
  const [activatedAttempt, setActivatedAttempt] = useState<number>();
  const wasActivated = Boolean(
    attemptId !== undefined &&
    (activatedAttempt === attemptId || agent?.credential_active),
  );
  const expired = Boolean(
    reveal &&
    attemptId !== undefined &&
    (expiredAttempt === attemptId ||
      (!agent?.credential_active &&
        !wasActivated &&
        Date.parse(reveal.expiresAt) <= Date.now())),
  );

  useEffect(() => {
    if (
      attemptId !== undefined &&
      agent?.credential_active &&
      activatedAttempt !== attemptId
    ) {
      setActivatedAttempt(attemptId);
    }
  }, [attemptId, agent?.credential_active, activatedAttempt]);

  useEffect(() => {
    if (
      !reveal ||
      attemptId === undefined ||
      agent?.credential_active ||
      wasActivated ||
      expired
    )
      return;
    const delayMs = Math.max(0, Date.parse(reveal.expiresAt) - Date.now());
    const timer = setTimeout(() => {
      setExpiredAttempt(attemptId);
    }, delayMs);
    return () => clearTimeout(timer);
  }, [reveal, attemptId, agent?.credential_active, wasActivated, expired]);

  const manualRefresh = useAction();
  const lost = accessLost(binding.error) || accessLost(manualRefresh.error);
  const state = deriveAgentOnboardingState({
    codeIssued: Boolean(reveal),
    hasCode: Boolean(reveal?.code || reveal?.autoHarness),
    wasActivated,
    agentMissing: Boolean(reveal && bindingLoaded && !agent),
    expired,
    accessLost: lost,
    agent,
  });

  const clearCodeRef = useRef(clearCode);
  clearCodeRef.current = clearCode;
  useEffect(() => {
    if (attemptId !== undefined && reveal?.code && state.phase !== "waiting") {
      clearCodeRef.current(attemptId);
    }
  }, [attemptId, reveal?.code, state.phase]);

  const refetchRef = useRef(binding.refetch);
  refetchRef.current = binding.refetch;
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  const syncedAttempt = useRef<number | undefined>(undefined);

  useEffect(() => {
    if (!state.shouldPoll) return;
    return startVisibilityPolling({
      poll: () => refetchRef.current(),
    });
  }, [state.shouldPoll]);

  useEffect(() => {
    if (attemptId === undefined || !state.connected) return;
    if (syncedAttempt.current === attemptId) return;
    syncedAttempt.current = attemptId;
    void refreshRef.current();
  }, [attemptId, state.connected]);

  const refreshNow = () => {
    void manualRefresh.run(async () => {
      await refetchRef.current();
    });
  };

  return {
    state: reveal?.autoHarness ? { ...state, shouldWarnOnClose: false } : state,
    agent,
    error: manualRefresh.error ?? binding.error,
    refreshing: manualRefresh.pending,
    refreshNow,
  };
}

export function useAgentConnectFlow(close: () => void, refresh: () => unknown) {
  const [reveal, setReveal] = useState<IssuedConnection>();
  const [issuing, setIssuing] = useState(false);
  const [formError, setFormError] = useState<unknown>(null);
  const [warn, setWarn] = useState(false);
  const regenerate = useAction();
  const connection = useAgentConnectionStatus(
    reveal,
    (attemptId) => {
      setReveal((current) =>
        current?.attemptId === attemptId
          ? { ...current, code: undefined }
          : current,
      );
    },
    refresh,
  );
  useNavigationDraft(
    connection.state.shouldWarnOnClose,
    "machine",
    "runtime.tokenCloseWarning",
  );
  useEffect(() => {
    if (!connection.state.shouldWarnOnClose && warn) setWarn(false);
  }, [connection.state.shouldWarnOnClose, warn]);

  function revealConnection(issued: NewConnection) {
    setFormError(null);
    setReveal({ ...issued, attemptId: createConnectAttemptId() });
    void refresh();
  }
  async function issueExisting(
    path: AgentPath,
    harness: string,
    channel: string,
    submittedPermissions?: IssuedConnection["submittedPermissions"],
  ) {
    const { code, agent_id, expires_at } = authorizedData(
      await api.POST(
        "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/connect-code",
        { params: { path } },
      ),
    );
    revealConnection({
      path: { ...path, agent: agent_id },
      code,
      expiresAt: expires_at,
      harness,
      channel,
      submittedPermissions,
    });
  }
  function exit() {
    if (connection.state.shouldWarnOnClose) setWarn(true);
    else close();
  }
  return {
    reveal,
    issuing,
    setIssuing,
    formError,
    setFormError,
    warn,
    cancelWarn: () => setWarn(false),
    close,
    exit,
    revealConnection,
    issueExisting,
    regenerate,
    connection,
  };
}

export type AgentConnectFlow = ReturnType<typeof useAgentConnectFlow>;

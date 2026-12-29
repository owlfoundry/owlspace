import { useQuery } from "@tanstack/react-query";
import {
  createContext,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import { Link, useLocation, useNavigate } from "react-router";
import type { People } from "../../api/boards";
import {
  canReplay,
  channelOutbox,
  dismissChannelMessage,
  enqueueChannelMessage,
  retryChannelMessage,
} from "../../api/channel-outbox";
import {
  channelApi,
  openDm,
  refreshDiscussions,
  setDmVisibility,
  type DiscussionPath,
} from "../../api/discussions";
import {
  api,
  ApiError,
  required,
  scopeGeneration,
  sessionProof,
  useScopeGeneration,
  type Schema,
} from "../../api/session";
import { accessLost, type Scope } from "../../api/workspace";
import { AgentLabel } from "../../components/AgentLabel";
import {
  AgentBadge,
  Avatar,
  Button,
  Dialog,
  ErrorState,
  Icon,
  Textarea,
} from "../../components/ui";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { useAction } from "../../components/ui/action";
import { isComposingKey } from "../../components/ui/ime";
import { codeLabel } from "../../i18n/labels";
import { useLocale, type Key } from "../../i18n/provider";
import { agentRuntimeIcon, runtimeName } from "../fleet/Runtime";
import { existingAgentDm } from "../fleet/agent-dm";
import {
  agentDmState,
  existingHumanDm,
  humanDmState,
} from "./conversation-directory";

type ProfileTarget = { kind: "human" | "agent"; id: string; name: string };
type QuickSend = {
  path: DiscussionPath;
  generation: number;
  key: string;
};
type QuickDraft = { text: string; queued?: QuickSend | undefined };
type Selection = { target: ProfileTarget; anchor: HTMLButtonElement };
const ProfileContext = createContext<{
  id: string;
  selection: Selection | null;
  open: (_target: ProfileTarget, _anchor: HTMLButtonElement) => void;
} | null>(null);

export function useProfileTrigger(target: ProfileTarget | null) {
  const profile = useContext(ProfileContext);
  const ref = useRef<HTMLButtonElement>(null);
  if (!profile || !target) return undefined;
  const active =
    !!profile.selection && profile.selection.anchor === ref.current;
  return {
    ref,
    "aria-haspopup": "dialog" as const,
    "aria-controls": active ? profile.id : undefined,
    "aria-expanded": active,
    onClick: (event: MouseEvent<HTMLButtonElement>) =>
      profile.open(target, event.currentTarget),
  };
}

export function ProfileAvatar({
  kind,
  name,
  src,
  presence,
  harness,
}: {
  kind: ProfileTarget["kind"];
  name: string;
  src?: string | null | undefined;
  presence: People["agents"][number]["presence"];
  harness?: string | null | undefined;
}) {
  return (
    <span className="directory-avatar">
      {kind === "agent" ? (
        <AgentBadge
          name={name}
          status={presence}
          {...agentRuntimeIcon(harness)}
        />
      ) : (
        <>
          <Avatar name={name} src={src} />
          <i
            className={`presence-dot presence-dot--${presence}`}
            aria-hidden="true"
          />
        </>
      )}
    </span>
  );
}

function positionProfile(element: HTMLElement, trigger: HTMLElement) {
  const margin = 12;
  const gap = 8;
  const anchor = trigger.getBoundingClientRect();
  const { width, height } = element.getBoundingClientRect();
  const preferredLeft = anchor.left - width - gap;
  const left = preferredLeft >= margin ? preferredLeft : anchor.right + gap;
  element.style.left = `${Math.max(margin, Math.min(left, window.innerWidth - width - margin))}px`;
  element.style.top = `${Math.max(margin, Math.min(anchor.top - gap, window.innerHeight - height - margin))}px`;
}

export function ProfileProvider({
  children,
  scope,
  account,
  dmsBase,
  agentsBase,
  people,
  channels,
  readOnly,
  isViewer,
  workspaceAdmin,
  desktop,
}: {
  children: ReactNode;
  scope: Scope;
  account: string;
  dmsBase: string;
  agentsBase: string | undefined;
  people: People;
  channels: readonly Schema<"ChannelSummary">[];
  readOnly: boolean;
  isViewer: boolean;
  workspaceAdmin: boolean;
  desktop: boolean;
}) {
  const { t } = useLocale();
  const id = useId();
  const location = useLocation();
  const generation = useScopeGeneration(scope);
  const [selection, setSelection] = useState<Selection | null>(null);
  // A response may arrive after the popover closes or the route or authority changes.
  const openEpoch = useRef<Selection | null>(null);
  const drafts = useRef(new Map<string, QuickDraft>());
  useLayoutEffect(() => {
    setSelection(null);
    return () => {
      openEpoch.current = null;
    };
  }, [account, scope.org, scope.workspace, generation, location.key, desktop]);
  useLayoutEffect(() => {
    drafts.current.clear();
  }, [account, scope.org, scope.workspace, generation]);
  const close = (restoreFocus = false) => {
    const anchor = openEpoch.current?.anchor;
    openEpoch.current = null;
    setSelection(null);
    if (restoreFocus && anchor?.isConnected)
      anchor.focus({ preventScroll: true });
  };
  const open = (target: ProfileTarget, anchor: HTMLButtonElement) => {
    if (openEpoch.current?.anchor === anchor) {
      close(true);
      return;
    }
    const next = { target, anchor };
    openEpoch.current = next;
    setSelection(next);
  };
  const panel = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = panel.current;
    if (!selection || !desktop || !element) return;
    element.showPopover();
    const reposition = () => positionProfile(element, selection.anchor);
    reposition();
    const observer =
      typeof window.ResizeObserver === "function"
        ? new window.ResizeObserver(reposition)
        : undefined;
    observer?.observe(element, { box: "border-box" });
    element.focus({ preventScroll: true });
    const dismiss = (restoreFocus = false) => {
      openEpoch.current = null;
      setSelection(null);
      if (restoreFocus && selection.anchor.isConnected)
        selection.anchor.focus({ preventScroll: true });
    };
    const outside = (event: PointerEvent) => {
      if (
        event.target instanceof Node &&
        !element.contains(event.target) &&
        !selection.anchor.contains(event.target)
      )
        dismiss();
    };
    const scroll = (event: Event) => {
      if (!(event.target instanceof Node) || !element.contains(event.target))
        dismiss();
    };
    const resize = () => dismiss();
    const escape = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.key !== "Escape") return;
      event.preventDefault();
      dismiss(true);
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", escape);
    window.addEventListener("scroll", scroll, true);
    window.addEventListener("resize", resize);
    return () => {
      observer?.disconnect();
      element.hidePopover();
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", escape);
      window.removeEventListener("scroll", scroll, true);
      window.removeEventListener("resize", resize);
    };
  }, [selection, desktop]);

  const target = selection?.target;
  const draftKey = target && `${target.kind}:${target.id}`;
  const body = selection && draftKey && (
    <ProfileCard
      key={draftKey}
      target={selection.target}
      isCurrent={() => openEpoch.current === selection}
      close={close}
      savedDraft={drafts.current.get(draftKey)}
      saveDraft={(draft) => {
        if (openEpoch.current === selection) {
          if (draft.text) drafts.current.set(draftKey, draft);
          else drafts.current.delete(draftKey);
        }
      }}
      clearQueuedDraft={(key) => {
        if (drafts.current.get(draftKey)?.queued?.key === key)
          drafts.current.delete(draftKey);
      }}
      {...{
        scope,
        account,
        dmsBase,
        agentsBase,
        people,
        channels,
        readOnly,
        isViewer,
        workspaceAdmin,
      }}
    />
  );
  return (
    <ProfileContext.Provider value={{ selection, id, open }}>
      {children}
      {target &&
        (desktop ? (
          <div
            ref={panel}
            id={id}
            className="discussion-profile discussion-profile--anchored"
            popover="manual"
            role="dialog"
            aria-label={t("discussions.profileFor", { name: target.name })}
            tabIndex={-1}
          >
            {body}
          </div>
        ) : (
          <Dialog
            open
            kind="compact"
            title={t("discussions.profileFor", { name: target.name })}
            close={() => close()}
            dismissOnBackdrop
          >
            <div className="discussion-profile" id={id}>
              {body}
            </div>
          </Dialog>
        ))}
    </ProfileContext.Provider>
  );
}

function ProfileCard({
  target,
  scope,
  account,
  dmsBase,
  agentsBase,
  people,
  channels,
  readOnly,
  isViewer,
  workspaceAdmin,
  savedDraft,
  saveDraft,
  clearQueuedDraft,
  isCurrent,
  close,
}: {
  target: ProfileTarget;
  scope: Scope;
  account: string;
  dmsBase: string;
  agentsBase: string | undefined;
  people: People;
  channels: readonly Schema<"ChannelSummary">[];
  readOnly: boolean;
  isViewer: boolean;
  workspaceAdmin: boolean;
  savedDraft: QuickDraft | undefined;
  saveDraft: (_draft: QuickDraft) => void;
  clearQueuedDraft: (_key: string) => void;
  isCurrent: () => boolean;
  close: () => void;
}) {
  const { t } = useLocale();
  const navigate = useNavigate();
  const titleId = useId();
  const action = useAction();
  const [draft, setDraft] = useState(savedDraft?.text ?? "");
  const [queued, setQueued] = useState(savedDraft?.queued);
  const outbox = useQuery({
    ...channelOutbox(
      queued?.path ?? { ...scope, channel: "" },
      queued?.generation ?? 0,
    ),
    gcTime: queued ? Infinity : 0,
  }).data;
  const entry = queued && outbox?.entries.find(({ key }) => key === queued.key);
  const blockedByEarlier =
    entry && outbox?.entries[0]?.key !== entry.key
      ? outbox?.entries[0]?.failure
      : undefined;
  useEffect(() => {
    if (queued && !entry) {
      setDraft("");
      setQueued(undefined);
    }
  }, [queued, entry]);
  const agent =
    target.kind === "agent"
      ? people.agents.find(({ agent_id }) => agent_id === target.id)
      : undefined;
  const member =
    target.kind === "human"
      ? people.roster.find(({ account_id }) => account_id === target.id)
      : undefined;
  const existing =
    target.kind === "agent"
      ? isViewer
        ? undefined
        : existingAgentDm(channels, account, target.id)
      : existingHumanDm(channels, account, target.id);
  const agentState =
    agent &&
    agentDmState({
      agent,
      machineKind: agent.machine_kind,
      account,
      channels,
      readOnly,
      isViewer,
    });
  const humanState =
    member &&
    humanDmState({
      person: member,
      account,
      channels,
      readOnly,
      callerRostered:
        people.rosterPending ||
        people.roster.some(({ account_id }) => account_id === account),
    });
  const name =
    existing?.dm_agent_name ??
    agent?.name ??
    member?.display_name ??
    target.name;
  const presence = agent?.presence ?? member?.presence ?? "unknown";
  const harness = agent?.observed_runtime_state?.effective.harness;
  const machine =
    agent &&
    people.fleet.find((item) => item.machine.machine_id === agent.machine_id)
      ?.machine;
  const manage =
    agentsBase && agent && !readOnly && (workspaceAdmin || machine?.owned_by_me)
      ? `${agentsBase}?${new URLSearchParams({ agent: agent.agent_id })}`
      : undefined;
  const state = agentState ?? humanState;
  const canOpen = !!existing || state?.kind === "start";
  const canSend =
    !existing?.dm_agent_removed &&
    (state?.kind === "start" ||
      (state?.kind === "existing" && !state.viewOnly));
  const reason: Key | undefined = existing?.dm_agent_removed
    ? "discussions.removedAgent"
    : agentState
      ? agentState.statusKey
      : humanState?.kind === "self"
        ? "discussions.selfProfile"
        : humanState?.kind === "unavailable"
          ? humanState.reasonKey
          : humanState?.kind === "existing" && humanState.viewOnly
            ? "discussions.readOnlyHistory"
            : !state
              ? existing
                ? "discussions.readOnlyHistory"
                : "discussions.unknownProfile"
              : undefined;
  const go = (id: string) => {
    if (!isCurrent()) return;
    close();
    void navigate(`${dmsBase}/${id}`);
  };
  const open = (send: boolean) => {
    if (!canOpen || (send && (!canSend || !draft.trim() || queued))) return;
    void action.run(async () => {
      const proof = sessionProof(account, scope);
      const body = draft;
      try {
        const id =
          send || !existing
            ? (await openDm(scope, target.kind, target.id, proof())).id
            : existing.id;
        proof();
        if (!isCurrent()) return;
        const path = { ...scope, channel: id };
        if (existing?.dm_hidden)
          await setDmVisibility(path, account, { hidden: false });
        proof();
        if (!isCurrent()) return;
        if (!send) {
          void refreshDiscussions(scope);
          go(id);
          return;
        }
        const channel = required(
          await api.GET(channelApi, { params: { path } }),
        );
        proof();
        if (!isCurrent()) return;
        if (!channel.can_send || channel.dm_agent_removed)
          throw new ApiError(403);
        const generation = scopeGeneration(path);
        const key = crypto.randomUUID();
        const submission = { path, generation, key };
        enqueueChannelMessage(path, generation, {
          key,
          proof,
          file: null,
          mentions: [],
          body: { body, expected_thread_epoch: channel.thread_epoch },
          onDiscarded: () => clearQueuedDraft(key),
          onSent: () => {
            clearQueuedDraft(key);
            go(id);
          },
        });
        saveDraft({ text: body, queued: submission });
        setQueued(submission);
      } catch (error) {
        if (accessLost(error)) {
          void refreshDiscussions(scope);
          void people.refetchRoster();
          void people.refetchFleet();
        }
        throw error;
      }
    });
  };
  const editorLocked = action.pending || Boolean(queued);
  return (
    <>
      <div className="discussion-profile-banner">
        <ActionMenu label={t("common.moreActions")}>
          {manage && (
            <Link className="button button--quiet" to={manage} onClick={close}>
              {t("discussions.manageAgent")}
            </Link>
          )}
          <Button variant="quiet" onClick={close}>
            {t("common.close")}
          </Button>
        </ActionMenu>
      </div>
      <div className="discussion-profile-content">
        <ProfileAvatar
          kind={target.kind}
          name={name}
          src={member?.avatar_url}
          presence={presence}
          harness={harness}
        />
        <div className="discussion-profile-name">
          <h3 id={titleId}>
            <bdi>{name}</bdi>
          </h3>
          {target.kind === "agent" && <AgentLabel />}
        </div>
        <ul className="discussion-profile-facts meta" aria-labelledby={titleId}>
          <li>{codeLabel(t, presence)}</li>
          {harness && (
            <li>
              <bdi>{runtimeName(harness)}</bdi>
            </li>
          )}
          {machine && (
            <li>
              <bdi>{machine.name}</bdi>
            </li>
          )}
        </ul>
        {reason && <p className="discussion-profile-status">{t(reason)}</p>}
        {(canSend || Boolean(draft) || entry) && (
          <form
            className="discussion-profile-compose"
            onSubmit={(event) => {
              event.preventDefault();
              open(true);
            }}
          >
            <Textarea
              rows={2}
              aria-label={t("discussions.quickDm", { name })}
              placeholder={t("discussions.quickDm", { name })}
              value={draft}
              readOnly={!canSend || editorLocked}
              onChange={(event) => {
                setDraft(event.currentTarget.value);
                saveDraft({ text: event.currentTarget.value });
              }}
              onKeyDown={(event) => {
                if (
                  event.key !== "Enter" ||
                  event.shiftKey ||
                  isComposingKey(event)
                )
                  return;
                event.preventDefault();
                open(true);
              }}
            />
            <Button
              type="submit"
              variant="primary"
              size="sm"
              icon={<Icon name="send" />}
              aria-label={t("chat.send")}
              pending={
                (action.pending || !!entry) &&
                !entry?.failure &&
                !blockedByEarlier
              }
              disabled={!canSend || !draft.trim() || editorLocked}
            />
          </form>
        )}
        <ErrorState
          error={
            action.error ?? entry?.failure?.error ?? blockedByEarlier?.error
          }
        />
        <div className="discussion-profile-actions">
          {entry?.failure &&
            queued &&
            (entry.failure.uncertain ? (
              <Button
                size="sm"
                disabled={!canSend || !canReplay(entry)}
                onClick={() =>
                  retryChannelMessage(queued.path, queued.generation, entry)
                }
              >
                {t("chat.retrySend")}
              </Button>
            ) : (
              <Button
                size="sm"
                onClick={() => {
                  dismissChannelMessage(queued.path, queued.generation, entry);
                  saveDraft({ text: draft });
                  setQueued(undefined);
                }}
              >
                {t("discussions.editQuickDraft")}
              </Button>
            ))}
          {canOpen && (
            <Button
              size="sm"
              variant="quiet"
              disabled={action.pending}
              onClick={() => open(false)}
            >
              {t("discussions.openDm")}
            </Button>
          )}
        </div>
      </div>
    </>
  );
}

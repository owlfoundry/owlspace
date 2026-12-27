import { useId, useLayoutEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import type { People } from "../../api/boards";
import { openDm, refreshDiscussions } from "../../api/discussions";
import type { Schema } from "../../api/session";
import { accessLost, type Scope } from "../../api/workspace";
import { AgentLabel } from "../../components/AgentLabel";
import {
  AgentBadge,
  Avatar,
  ErrorState,
  Icon,
  Input,
} from "../../components/ui";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { agentRuntimeIcon } from "../fleet/Runtime";
import {
  agentDmState,
  humanDmState,
  sortAgents,
  sortMembers,
} from "./conversation-directory";

export function ConversationDirectory({
  scope,
  account,
  dmsBase,
  selectedChannelId,
  channels,
  people,
  readOnly,
  workspaceWrite,
  embedded = false,
  onNavigate,
}: {
  scope: Scope;
  account: string;
  dmsBase: string;
  selectedChannelId: string | undefined;
  channels: readonly Schema<"ChannelSummary">[];
  people: People;
  readOnly: boolean;
  workspaceWrite: boolean;
  embedded?: boolean;
  onNavigate?: () => void;
}) {
  const { t } = useLocale();
  const navigate = useNavigate();
  const idPrefix = useId();
  const [filter, setFilter] = useState("");
  const [openingKey, setOpeningKey] = useState<string | null>(null);
  const [openError, setOpenError] = useState<unknown>(null);
  const epoch = useRef<symbol | null>(null);

  useLayoutEffect(() => {
    epoch.current = Symbol();
    setFilter("");
    setOpeningKey(null);
    setOpenError(null);
    return () => {
      epoch.current = null;
    };
  }, [account, scope.org, scope.workspace]);

  const callerRostered =
    people.rosterPending ||
    people.roster.some((member) => member.account_id === account);
  const needle = filter.trim().toLowerCase();
  const totalCount = people.roster.length + people.agents.length;

  const sortedMembers = sortMembers(people.roster, account).filter((member) =>
    needle ? member.display_name.toLowerCase().includes(needle) : true,
  );
  const agentStates = new Map(
    people.agents.map((agent) => [
      agent.agent_id,
      agentDmState({ agent, account, channels, readOnly, workspaceWrite }),
    ]),
  );
  const sortedAgents = sortAgents(people.agents, agentStates).filter((agent) =>
    needle ? agent.name.toLowerCase().includes(needle) : true,
  );

  function goToExisting(channelId: string) {
    setOpenError(null);
    void navigate(`${dmsBase}/${channelId}`);
    onNavigate?.();
  }

  async function startDirect(kind: "human" | "agent", targetId: string) {
    const key = `${kind}:${targetId}`;
    if (openingKey || !epoch.current) return;
    const attempt = epoch.current;
    setOpeningKey(key);
    setOpenError(null);
    try {
      const channel = await openDm(scope, kind, targetId);
      if (epoch.current !== attempt) return;
      void refreshDiscussions(scope);
      void navigate(`${dmsBase}/${channel.id}`);
      onNavigate?.();
    } catch (error) {
      if (epoch.current !== attempt) return;
      setOpenError(error);
      if (accessLost(error)) {
        void refreshDiscussions(scope);
        void people.refetchRoster();
        void people.refetchFleet();
      }
    } finally {
      if (epoch.current === attempt) setOpeningKey(null);
    }
  }

  return (
    <div
      className={
        embedded
          ? "conversation-directory conversation-directory--embedded"
          : "conversation-directory"
      }
    >
      {!embedded && (
        <header className="directory-header">
          <h2 className="directory-title">{t("discussions.directoryLabel")}</h2>
          <span className="directory-count" aria-hidden="true">
            {totalCount}
          </span>
        </header>
      )}
      {totalCount >= 8 && (
        <div className="directory-search">
          <Input
            controlSize="full"
            type="search"
            value={filter}
            onChange={(event) => setFilter(event.currentTarget.value)}
            placeholder={t("discussions.filterDirectory")}
            aria-label={t("discussions.filterDirectory")}
          />
        </div>
      )}
      {openError ? (
        <div className="directory-alert">
          <ErrorState error={openError} />
        </div>
      ) : null}
      <div className="directory-sections">
        <section
          className="directory-section"
          aria-labelledby={`${idPrefix}-members`}
        >
          <div className="directory-section-head">
            <h3 id={`${idPrefix}-members`}>{t("discussions.membersGroup")}</h3>
            <span className="directory-section-count">
              {sortedMembers.length}
            </span>
          </div>
          {people.rosterError ? (
            <ErrorState
              error={people.rosterError}
              again={() => void people.refetchRoster()}
            />
          ) : people.rosterPending && !people.roster.length ? (
            <p className="muted directory-empty" role="status">
              {t("common.loading")}
            </p>
          ) : sortedMembers.length === 0 ? (
            <p className="muted directory-empty">
              {t(
                needle
                  ? "discussions.noDirectoryMatch"
                  : "discussions.noMembersInWorkspace",
              )}
            </p>
          ) : (
            <ul className="directory-list">
              {sortedMembers.map((person) => {
                const state = humanDmState({
                  person,
                  account,
                  channels,
                  readOnly,
                  callerRostered,
                });
                const isOpening = openingKey === `human:${person.account_id}`;
                const active =
                  state.kind === "existing" &&
                  selectedChannelId === state.channel.id;
                const reasonId =
                  state.kind === "unavailable"
                    ? `${idPrefix}-human-${person.account_id}-reason`
                    : undefined;
                const unreadMention =
                  state.kind === "existing" && state.channel.has_unread_mention;
                const unread =
                  state.kind === "existing" && state.channel.has_unread;
                const rowBody = (
                  <>
                    <span className="directory-avatar">
                      <Avatar
                        name={person.display_name}
                        src={person.avatar_url}
                      />
                      <i
                        className={`presence-dot presence-dot--${person.presence}`}
                        aria-hidden="true"
                      />
                    </span>
                    <span className="directory-copy">
                      <span className="directory-name-row">
                        <strong className="directory-name">
                          <bdi>{person.display_name}</bdi>
                        </strong>
                        {state.kind === "self" && (
                          <span className="directory-self-tag">
                            {t("discussions.youTag")}
                          </span>
                        )}
                      </span>
                      <span className="directory-meta" id={reasonId}>
                        <span>{codeLabel(t, person.presence)}</span>
                        {isOpening && (
                          <>
                            <span aria-hidden="true">·</span>
                            <span>{t("runtime.openingConversation")}</span>
                          </>
                        )}
                        {!isOpening && state.kind === "unavailable" && (
                          <>
                            <span aria-hidden="true">·</span>
                            <span>{t(state.reasonKey)}</span>
                          </>
                        )}
                        {!isOpening &&
                          state.kind === "existing" &&
                          state.viewOnly && (
                            <>
                              <span aria-hidden="true">·</span>
                              <span>{t("discussions.readOnlyHistory")}</span>
                            </>
                          )}
                      </span>
                    </span>
                    {unreadMention ? (
                      <bdi
                        className="nav-cue"
                        aria-label={t("common.unreadMention")}
                      >
                        @
                      </bdi>
                    ) : unread ? (
                      <span
                        className="nav-cue-dot"
                        role="img"
                        aria-label={t("common.unread")}
                      />
                    ) : state.kind === "start" || state.kind === "existing" ? (
                      <span className="directory-action-cue" aria-hidden="true">
                        <Icon name="chat" />
                      </span>
                    ) : null}
                  </>
                );
                if (state.kind === "self") {
                  return (
                    <li key={person.account_id}>
                      <div className="directory-row directory-row--self">
                        {rowBody}
                      </div>
                    </li>
                  );
                }
                return (
                  <li key={person.account_id}>
                    <button
                      type="button"
                      className="directory-row"
                      data-active={active || undefined}
                      data-unavailable={
                        state.kind === "unavailable" || undefined
                      }
                      disabled={
                        state.kind === "unavailable" || Boolean(openingKey)
                      }
                      aria-busy={isOpening || undefined}
                      aria-describedby={reasonId}
                      aria-label={
                        state.kind === "existing"
                          ? t("discussions.openDmWith", {
                              name: person.display_name,
                            })
                          : state.kind === "start"
                            ? t("discussions.messagePerson", {
                                name: person.display_name,
                              })
                            : person.display_name
                      }
                      onClick={() => {
                        if (state.kind === "existing") {
                          goToExisting(state.channel.id);
                        } else if (state.kind === "start") {
                          void startDirect("human", person.account_id);
                        }
                      }}
                    >
                      {rowBody}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </section>

        <section
          className="directory-section"
          aria-labelledby={`${idPrefix}-agents`}
        >
          <div className="directory-section-head">
            <h3 id={`${idPrefix}-agents`}>{t("discussions.agentsGroup")}</h3>
            <span className="directory-section-count">
              {sortedAgents.length}
            </span>
          </div>
          {people.fleetError ? (
            <ErrorState
              error={people.fleetError}
              again={() => void people.refetchFleet()}
            />
          ) : people.fleetPending && !people.agents.length ? (
            <p className="muted directory-empty" role="status">
              {t("common.loading")}
            </p>
          ) : sortedAgents.length === 0 ? (
            <p className="muted directory-empty">
              {t(
                needle
                  ? "discussions.noDirectoryMatch"
                  : "discussions.noAgentsInWorkspace",
              )}
            </p>
          ) : (
            <ul className="directory-list">
              {sortedAgents.map((agent) => {
                const state =
                  agentStates.get(agent.agent_id) ??
                  agentDmState({
                    agent,
                    account,
                    channels,
                    readOnly,
                    workspaceWrite,
                  });
                const isOpening = openingKey === `agent:${agent.agent_id}`;
                const active =
                  state.kind === "existing" &&
                  selectedChannelId === state.channel.id;
                const reasonId = `${idPrefix}-agent-${agent.agent_id}-status`;
                const badgeIcon = agentRuntimeIcon(
                  agent.observed_runtime_state?.effective.harness,
                );
                const availabilityText = isOpening
                  ? t("runtime.openingConversation")
                  : state.kind === "unavailable"
                    ? t(state.reasonKey)
                    : state.kind === "existing" && state.viewOnly
                      ? t("discussions.readOnlyHistory")
                      : state.availability === "ready"
                        ? t("discussions.agentReady")
                        : t("discussions.agentQueuedOffline");
                const unreadMention =
                  state.kind === "existing" && state.channel.has_unread_mention;
                const unread =
                  state.kind === "existing" && state.channel.has_unread;
                return (
                  <li key={agent.agent_id}>
                    <button
                      type="button"
                      className="directory-row"
                      data-active={active || undefined}
                      data-unavailable={
                        state.kind === "unavailable" || undefined
                      }
                      disabled={
                        state.kind === "unavailable" || Boolean(openingKey)
                      }
                      aria-busy={isOpening || undefined}
                      aria-describedby={reasonId}
                      aria-label={t("discussions.messageAgentLabel", {
                        name: agent.name,
                      })}
                      onClick={() => {
                        if (state.kind === "existing") {
                          goToExisting(state.channel.id);
                        } else if (state.kind === "start") {
                          void startDirect("agent", agent.agent_id);
                        }
                      }}
                    >
                      <span className="directory-avatar">
                        <AgentBadge
                          name={agent.name}
                          status={agent.presence}
                          {...badgeIcon}
                        />
                      </span>
                      <span className="directory-copy">
                        <span className="directory-name-row">
                          <strong className="directory-name">
                            <bdi>{agent.name}</bdi>
                          </strong>
                          <AgentLabel />
                        </span>
                        <span
                          className="directory-meta"
                          id={reasonId}
                          data-availability={state.availability}
                        >
                          <span>{codeLabel(t, agent.presence)}</span>
                          <span aria-hidden="true">·</span>
                          <span
                            className={
                              state.availability === "unavailable"
                                ? "directory-availability directory-availability--unavailable"
                                : "directory-availability"
                            }
                          >
                            {availabilityText}
                          </span>
                        </span>
                      </span>
                      {unreadMention ? (
                        <bdi
                          className="nav-cue"
                          aria-label={t("common.unreadMention")}
                        >
                          @
                        </bdi>
                      ) : unread ? (
                        <span
                          className="nav-cue-dot"
                          role="img"
                          aria-label={t("common.unread")}
                        />
                      ) : state.kind === "start" ||
                        state.kind === "existing" ? (
                        <span
                          className="directory-action-cue"
                          aria-hidden="true"
                        >
                          <Icon name="chat" />
                        </span>
                      ) : null}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      </div>
    </div>
  );
}

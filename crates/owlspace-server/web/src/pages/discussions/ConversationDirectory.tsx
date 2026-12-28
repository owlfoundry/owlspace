import { useId, useLayoutEffect, useRef, useState } from "react";
import { Link, useLocation, useNavigate } from "react-router";
import type { People } from "../../api/boards";
import { openDm, refreshDiscussions } from "../../api/discussions";
import type { Schema } from "../../api/session";
import { accessLost, type Scope } from "../../api/workspace";
import { AgentLabel } from "../../components/AgentLabel";
import {
  AgentBadge,
  Avatar,
  Button,
  Dialog,
  ErrorState,
  Icon,
  Input,
} from "../../components/ui";
import { Tooltip } from "../../components/ui/Tooltip";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { agentRuntimeIcon, runtimeName } from "../fleet/Runtime";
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
  agentsBase,
  selectedChannelId,
  channels,
  people,
  readOnly,
  isViewer,
  embedded = false,
  onNavigate,
}: {
  scope: Scope;
  account: string;
  dmsBase: string;
  agentsBase?: string | undefined;
  selectedChannelId: string | undefined;
  channels: readonly Schema<"ChannelSummary">[];
  people: People;
  readOnly: boolean;
  isViewer: boolean;
  embedded?: boolean;
  onNavigate?: () => void;
}) {
  const { t } = useLocale();
  const navigate = useNavigate();
  const location = useLocation();
  const idPrefix = useId();
  const [filter, setFilter] = useState("");
  const [detailsId, setDetailsId] = useState<string>();
  const details = people.agents.find(({ agent_id }) => agent_id === detailsId);
  const [openingKey, setOpeningKey] = useState<string | null>(null);
  const [openError, setOpenError] = useState<unknown>(null);
  const openEpoch = useRef<symbol | null>(null);

  useLayoutEffect(() => {
    setFilter("");
    setDetailsId(undefined);
  }, [account, scope.org, scope.workspace]);

  // Any account, scope, or route navigation invalidates in-flight DM opens so
  // delayed responses or failures never hijack a newly selected conversation.
  useLayoutEffect(() => {
    openEpoch.current = Symbol();
    setOpeningKey(null);
    setOpenError(null);
    return () => {
      openEpoch.current = null;
    };
  }, [
    account,
    scope.org,
    scope.workspace,
    location.pathname,
    selectedChannelId,
  ]);

  const callerRostered =
    people.rosterPending ||
    people.roster.some((member) => member.account_id === account);
  const totalCount = people.roster.length + people.agents.length;
  const showFilter = totalCount > 0 && (totalCount >= 8 || filter.length > 0);
  const needle = showFilter ? filter.trim().toLowerCase() : "";

  const sortedMembers = sortMembers(people.roster, account).filter((member) =>
    needle ? member.display_name.toLowerCase().includes(needle) : true,
  );
  const agentStates = new Map(
    people.agents.map((agent) => [
      agent.agent_id,
      agentDmState({
        agent,
        machineKind: agent.machine_kind,
        account,
        channels,
        readOnly,
        isViewer,
      }),
    ]),
  );
  const sortedAgents = sortAgents(people.agents, agentStates).filter((agent) =>
    needle ? agent.name.toLowerCase().includes(needle) : true,
  );

  function goToExisting(channelId: string) {
    openEpoch.current = Symbol();
    setOpeningKey(null);
    setOpenError(null);
    void navigate(`${dmsBase}/${channelId}`);
    onNavigate?.();
  }

  async function startDirect(kind: "human" | "agent", targetId: string) {
    const key = `${kind}:${targetId}`;
    if (openingKey || !openEpoch.current) return;
    const attempt = openEpoch.current;
    setOpeningKey(key);
    setOpenError(null);
    try {
      const channel = await openDm(scope, kind, targetId);
      if (openEpoch.current !== attempt) return;
      void refreshDiscussions(scope);
      void navigate(`${dmsBase}/${channel.id}`);
      onNavigate?.();
    } catch (error) {
      if (openEpoch.current !== attempt) return;
      setOpenError(error);
      if (accessLost(error)) {
        void refreshDiscussions(scope);
        void people.refetchRoster();
        void people.refetchFleet();
      }
    } finally {
      if (openEpoch.current === attempt) setOpeningKey(null);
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
      {showFilter && (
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
                    machineKind: agent.machine_kind,
                    account,
                    channels,
                    readOnly,
                    isViewer,
                  });
                const isOpening = openingKey === `agent:${agent.agent_id}`;
                const active =
                  state.kind === "existing" &&
                  selectedChannelId === state.channel.id;
                const reasonId = `${idPrefix}-agent-${agent.agent_id}-status`;
                const badgeIcon = agentRuntimeIcon(
                  agent.observed_runtime_state?.effective.harness,
                );
                const statusText = isOpening
                  ? t("runtime.openingConversation")
                  : t(state.statusKey);
                const unreadMention =
                  state.kind === "existing" && state.channel.has_unread_mention;
                const unread =
                  state.kind === "existing" && state.channel.has_unread;
                return (
                  <li key={agent.agent_id} className="directory-agent-row">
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
                              name: agent.name,
                            })
                          : state.kind === "start"
                            ? t("discussions.messageAgentLabel", {
                                name: agent.name,
                              })
                            : agent.name
                      }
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
                          data-availability={state.status}
                        >
                          <span>{codeLabel(t, agent.presence)}</span>
                          <span aria-hidden="true">·</span>
                          <span
                            className={
                              state.status === "unavailable"
                                ? "directory-availability directory-availability--unavailable"
                                : "directory-availability"
                            }
                          >
                            {statusText}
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
                    <Tooltip
                      text={t("runtime.detailsForAgent", { name: agent.name })}
                    >
                      {agentsBase ? (
                        <Link
                          className="button button--quiet directory-agent-details"
                          to={`${agentsBase}?${new URLSearchParams({ agent: agent.agent_id })}`}
                          aria-label={t("runtime.detailsForAgent", {
                            name: agent.name,
                          })}
                          onClick={onNavigate}
                        >
                          <Icon name="settings" />
                        </Link>
                      ) : (
                        <Button
                          className="directory-agent-details"
                          variant="quiet"
                          icon={<Icon name="settings" />}
                          aria-label={t("runtime.detailsForAgent", {
                            name: agent.name,
                          })}
                          onClick={() => setDetailsId(agent.agent_id)}
                        />
                      )}
                    </Tooltip>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
        {details && (
          <Dialog
            open
            title={details.name}
            close={() => setDetailsId(undefined)}
          >
            <p className="row">
              <AgentLabel />
              {codeLabel(t, details.presence)}
            </p>
            {details.observed_runtime_state?.effective.harness && (
              <p>
                {runtimeName(details.observed_runtime_state.effective.harness)}
              </p>
            )}
          </Dialog>
        )}
      </div>
    </div>
  );
}

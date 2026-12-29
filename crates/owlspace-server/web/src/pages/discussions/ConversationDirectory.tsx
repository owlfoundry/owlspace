import { useId, useLayoutEffect, useState } from "react";
import type { People } from "../../api/boards";
import type { Schema } from "../../api/session";
import { AgentLabel } from "../../components/AgentLabel";
import { ErrorState, Input } from "../../components/ui";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import {
  agentDmState,
  sortAgents,
  sortMembers,
} from "./conversation-directory";
import { ProfileAvatar, useProfileTrigger } from "./ProfilePopover";

function DirectoryRow({
  id,
  kind,
  name,
  presence,
  avatar,
  harness,
  subtitle,
  self,
}: {
  id: string;
  kind: "agent" | "human";
  name: string;
  presence: People["agents"][number]["presence"];
  avatar?: string | null | undefined;
  harness?: string | null | undefined;
  subtitle: string;
  self?: boolean;
}) {
  const { t } = useLocale();
  const trigger = useProfileTrigger({ kind, id, name });
  return (
    <li>
      <button type="button" className="directory-row" {...trigger}>
        <ProfileAvatar
          kind={kind}
          name={name}
          src={avatar}
          presence={presence}
          harness={harness}
        />
        <span className="directory-copy">
          <span className="directory-name-row">
            <strong className="directory-name">
              <bdi>{name}</bdi>
            </strong>
            {kind === "agent" && <AgentLabel />}
            {self && (
              <span className="directory-self-tag">
                {t("discussions.youTag")}
              </span>
            )}
          </span>
          <span className="directory-meta">{subtitle}</span>
        </span>
      </button>
    </li>
  );
}

export function ConversationDirectory({
  account,
  channels,
  people,
  readOnly,
  isViewer,
  embedded = false,
}: {
  account: string;
  channels: readonly Schema<"ChannelSummary">[];
  people: People;
  readOnly: boolean;
  isViewer: boolean;
  embedded?: boolean;
}) {
  const { t } = useLocale();
  const idPrefix = useId();
  const [filter, setFilter] = useState("");
  useLayoutEffect(() => setFilter(""), [account]);
  const totalCount = people.roster.length + people.agents.length;
  const showFilter = totalCount >= 8 || filter.length > 0;
  const needle = filter.trim().toLowerCase();
  const members = sortMembers(people.roster, account).filter(
    ({ display_name }) => display_name.toLowerCase().includes(needle),
  );
  const states = new Map(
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
  const agents = sortAgents(people.agents, states).filter(({ name }) =>
    name.toLowerCase().includes(needle),
  );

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
      <div className="directory-sections">
        <section
          className="directory-section"
          aria-labelledby={`${idPrefix}-members`}
        >
          <div className="directory-section-head">
            <h3 id={`${idPrefix}-members`}>
              {t("discussions.membersGroup")}{" "}
              <span className="directory-section-count">
                — {members.length}
              </span>
            </h3>
          </div>
          {people.rosterError ? (
            <ErrorState
              error={people.rosterError}
              again={() => void people.refetchRoster()}
            />
          ) : people.rosterPending && !members.length ? (
            <p className="muted directory-empty" role="status">
              {t("common.loading")}
            </p>
          ) : members.length ? (
            <ul className="directory-list">
              {members.map((member) => (
                <DirectoryRow
                  key={member.account_id}
                  id={member.account_id}
                  name={member.display_name}
                  kind="human"
                  presence={member.presence}
                  avatar={member.avatar_url}
                  self={member.account_id === account}
                  subtitle={codeLabel(t, member.presence)}
                />
              ))}
            </ul>
          ) : (
            <p className="muted directory-empty">
              {t(
                needle
                  ? "discussions.noDirectoryMatch"
                  : "discussions.noMembersInWorkspace",
              )}
            </p>
          )}
        </section>
        <section
          className="directory-section"
          aria-labelledby={`${idPrefix}-agents`}
        >
          <div className="directory-section-head">
            <h3 id={`${idPrefix}-agents`}>
              {t("discussions.agentsGroup")}{" "}
              <span className="directory-section-count">— {agents.length}</span>
            </h3>
          </div>
          {people.fleetError ? (
            <ErrorState
              error={people.fleetError}
              again={() => void people.refetchFleet()}
            />
          ) : people.fleetPending && !agents.length ? (
            <p className="muted directory-empty" role="status">
              {t("common.loading")}
            </p>
          ) : agents.length ? (
            <ul className="directory-list">
              {agents.map((agent) => (
                <DirectoryRow
                  key={agent.agent_id}
                  id={agent.agent_id}
                  name={agent.name}
                  kind="agent"
                  presence={agent.presence}
                  harness={agent.observed_runtime_state?.effective.harness}
                  subtitle={t(
                    states.get(agent.agent_id)?.statusKey ??
                      "discussions.agentCanMessage",
                  )}
                />
              ))}
            </ul>
          ) : (
            <p className="muted directory-empty">
              {t(
                needle
                  ? "discussions.noDirectoryMatch"
                  : "discussions.noAgentsInWorkspace",
              )}
            </p>
          )}
        </section>
      </div>
    </div>
  );
}

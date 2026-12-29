import type { Translate } from "../i18n/provider";
import type { People } from "./boards";
import type { Schema } from "./session";

export type MentionRef = { kind: "human" | "agent"; id: string };
type MentionFields = {
  mentioned_account_ids: string[];
  mentioned_agent_ids: string[];
};

export function mentionRefs(fields: MentionFields): MentionRef[] {
  return [
    ...fields.mentioned_account_ids.map((id): MentionRef => ({
      kind: "human",
      id,
    })),
    ...fields.mentioned_agent_ids.map((id): MentionRef => ({
      kind: "agent",
      id,
    })),
  ];
}

export function mentionFields(mentions: readonly MentionRef[]): MentionFields {
  return {
    mentioned_account_ids: mentions
      .filter(({ kind }) => kind === "human")
      .map(({ id }) => id),
    mentioned_agent_ids: mentions
      .filter(({ kind }) => kind === "agent")
      .map(({ id }) => id),
  };
}

export const mentionKey = ({ kind, id }: MentionRef) => `${kind}:${id}`;

export function discussionAuthor(
  entry: {
    author_account_id?: string | null;
    author_principal_id?: string | null;
  },
  account: string,
) {
  if (entry.author_account_id)
    return {
      kind: "human" as const,
      id: entry.author_account_id,
      own: entry.author_account_id === account,
    };
  if (entry.author_principal_id)
    return {
      kind: "agent" as const,
      id: entry.author_principal_id,
      own: false,
    };
  return null;
}

export function discussionIdentity(
  channel: Schema<"Channel">,
  account: string,
  people: Pick<People, "agents" | "roster">,
  t: Translate,
  fallback?: string,
): {
  name: string;
  presence: People["agents"][number]["presence"];
  avatarUrl: string | null;
  harness: string | null;
} {
  if (channel.kind === "dm") {
    const agent = people.agents.find(
      (item) => item.agent_id === channel.dm_agent_id,
    );
    return {
      name:
        channel.dm_agent_name ??
        agent?.name ??
        fallback ??
        t("discussions.agent"),
      presence: agent?.presence ?? "unknown",
      avatarUrl: null,
      harness: agent?.observed_runtime_state?.effective.harness ?? null,
    };
  }
  if (channel.kind === "human_dm") {
    const peer =
      channel.human_low_account_id === account
        ? channel.human_high_account_id
        : channel.human_low_account_id;
    const member = people.roster.find((person) => person.account_id === peer);
    return {
      name: member?.display_name ?? fallback ?? t("chat.humanDm"),
      presence: member?.presence ?? "unknown",
      avatarUrl: member?.avatar_url ?? null,
      harness: null,
    };
  }
  return {
    name: channel.name ?? fallback ?? t("chat.channel"),
    presence: "unknown",
    avatarUrl: null,
    harness: null,
  };
}

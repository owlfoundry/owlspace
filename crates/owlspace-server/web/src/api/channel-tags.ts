import type { Schema } from "./session";

type Summary = Schema<"ChannelSummary">;
export type TagChoice = { key: string; name: string };

export function tagGroups(channels: readonly Summary[]) {
  const groups = new Map<string, { tag: TagChoice; channels: Summary[] }>();
  for (const channel of channels) {
    if (channel.kind !== "public" && channel.kind !== "private") continue;
    for (const [index, name] of (channel.tags ?? []).entries()) {
      const key = channel.tag_keys?.[index] ?? tagSearchKey(name);
      let group = groups.get(key);
      if (!group) {
        group = { tag: { key, name }, channels: [] };
        groups.set(key, group);
      }
      if (!group.channels.some(({ id }) => id === channel.id))
        group.channels.push(channel);
    }
  }
  return [...groups.values()];
}

// Search is forgiving; the canonical grouping and validation keys come from Core.
export const tagSearchKey = (value: string) =>
  value.trim().normalize("NFC").toLowerCase();

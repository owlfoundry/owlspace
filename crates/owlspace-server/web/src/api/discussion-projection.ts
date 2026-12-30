import type { Schema } from "./session";
import { workspaceKey, type AppQueryKey, type Scope } from "./query-keys.ts";

type Revision = { id: string; revision: number };
type Summary = Revision &
  Schema<"BodyProjection"> & {
    metadata_truncated?: boolean;
  };

export const needsDiscussionDetail = (entry: Summary) =>
  entry.body_truncated || entry.metadata_truncated === true;

export function completeDiscussion<T extends Revision>(
  summary: Summary & T,
  detail: T | undefined,
): T | undefined {
  if (!needsDiscussionDetail(summary)) return summary;
  if (detail?.id === summary.id && detail.revision === summary.revision)
    return detail;
}

export const discussionDetailKey = (
  scope: Scope,
  domain: "channels" | "cards",
  owner: string,
  entry: { id: string; revision: number | "latest" },
  generation: number,
) =>
  workspaceKey(scope, domain, "discussion-detail", {
    ownerId: owner,
    entryId: entry.id,
    revision: entry.revision,
    generation,
  });

export const isLocalChannelState = ([key]: AppQueryKey) =>
  key.domain === "channels" &&
  (key.resource === "acknowledgments" || key.resource === "outbox");

export const isDiscussionBodyQuery = ([key]: AppQueryKey) =>
  (key.domain === "channels" || key.domain === "cards") &&
  key.resource === "discussion-detail";

import type { Schema } from "./session";
import { workspaceKey, type Scope } from "./workspace-cache.ts";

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
  workspaceKey(
    scope,
    domain,
    owner,
    "discussion-detail",
    entry.id,
    entry.revision,
    generation,
  );

export const isLocalChannelState = (key: readonly unknown[]) =>
  key[0] === "workspace" &&
  key[3] === "channels" &&
  (key[5] === "acknowledgments" || key[5] === "outbox");

export const isDiscussionBodyQuery = (key: readonly unknown[]) =>
  key[0] === "workspace" &&
  (key[3] === "channels" || key[3] === "cards") &&
  key[5] === "discussion-detail";

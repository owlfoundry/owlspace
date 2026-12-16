import type { Schema } from "./session";

export function inboxNoticeAnchor(notice: Schema<"InboxNotice">) {
  if (notice.anchor_kind === "card") {
    if (notice.gate_id && !notice.resolved_at) return "#blocking-gate";
    return notice.comment_id ? `#comment-${notice.comment_id}` : "";
  }
  return notice.anchor_kind === "channel" && notice.message_id
    ? `?${new URLSearchParams({ message: notice.message_id })}`
    : "";
}

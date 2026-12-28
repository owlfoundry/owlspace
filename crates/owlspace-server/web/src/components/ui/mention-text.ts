import type { MentionRef } from "../../api/discussion-identity";

export type MentionAnchor = MentionRef & { label: string; start: number };
export type MentionQuery = { start: number; end: number; prefix: string };

export const mentionEnd = ({ label, start }: MentionAnchor) =>
  start + label.length + 1;
const beforeMention = /[\s([{“‘,，:：]/u;
const afterMention = /[\s)\]}.,!?;:，。！？；：、]/u;

export function mentionQuery(
  text: string,
  start: number,
  end: number,
  selected: readonly MentionAnchor[],
): MentionQuery | null {
  if (
    start !== end ||
    selected.some((item) => item.start < start && mentionEnd(item) >= start)
  )
    return null;
  const line = text.slice(text.lastIndexOf("\n", start - 1) + 1, start);
  const offset = line.lastIndexOf("@");
  if (offset === -1) return null;
  const from = start - line.length + offset;
  if (from > 0 && !beforeMention.test(text.charAt(from - 1))) return null;
  const prefix = line.slice(offset + 1);
  if (/^\s|\s$/u.test(prefix)) return null;
  const suffix = text.slice(start).match(/^[\p{L}\p{M}\p{N}_-]+/u)?.[0] ?? "";
  const to = end + suffix.length;
  if (selected.some((item) => item.start < to && mentionEnd(item) > from))
    return null;
  return { start: from, end: to, prefix };
}

export function rebaseMentions(
  previous: string,
  next: string,
  mentions: readonly MentionAnchor[],
  caret = next.length,
) {
  if (previous === next) return [...mentions];
  let start = 0;
  while (
    start < Math.min(caret, previous.length, next.length) &&
    previous[start] === next[start]
  )
    start++;
  let oldEnd = previous.length;
  let newEnd = next.length;
  while (
    oldEnd > start &&
    newEnd > start &&
    previous[oldEnd - 1] === next[newEnd - 1]
  ) {
    oldEnd--;
    newEnd--;
  }
  return mentions.flatMap((item) => {
    const position =
      mentionEnd(item) <= start
        ? item.start
        : item.start >= oldEnd
          ? item.start + newEnd - oldEnd
          : -1;
    if (position < 0 || !next.startsWith(`@${item.label}`, position)) return [];
    const before = next.charAt(position - 1);
    const after = next.charAt(position + item.label.length + 1);
    return (!before || beforeMention.test(before)) &&
      (!after || afterMention.test(after))
      ? [{ ...item, start: position }]
      : [];
  });
}

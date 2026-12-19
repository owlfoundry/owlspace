export type MarkdownFormat =
  | "bold"
  | "italic"
  | "code"
  | "link"
  | "list"
  | "orderedList"
  | "quote"
  | "codeBlock";

export function isComposing(event: { isComposing: boolean; keyCode: number }) {
  // Some IMEs report the committing Enter as keyCode 229 after isComposing clears.
  return event.isComposing || event.keyCode === 229;
}

export function markdownShortcut(event: {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): "bold" | "italic" | undefined {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey)
    return;
  switch (event.key.toLowerCase()) {
    case "b":
      return "bold";
    case "i":
      return "italic";
  }
}

export function formatMarkdown(
  value: string,
  start: number,
  end: number,
  format: MarkdownFormat,
) {
  function replace(text: string, from = 0, to = text.length) {
    return {
      value: value.slice(0, start) + text + value.slice(end),
      start: start + from,
      end: start + to,
    };
  }
  let selection = value.slice(start, end);
  if (format === "list" || format === "orderedList" || format === "quote") {
    start = start === 0 ? 0 : value.lastIndexOf("\n", start - 1) + 1;
    const endOfLine = value.indexOf(
      "\n",
      end > start && value[end - 1] === "\n" ? end - 1 : end,
    );
    end = endOfLine === -1 ? value.length : endOfLine;
    const prefix = (index: number) =>
      format === "orderedList"
        ? `${index + 1}. `
        : format === "list"
          ? "- "
          : "> ";
    selection = value.slice(start, end);
    const text = selection
      .split("\n")
      .map((line, index) => prefix(index) + line)
      .join("\n");
    return replace(text, prefix(0).length, text.length);
  }
  if (format === "link") {
    const label = selection.replace(/[[\]\\]/g, "\\$&");
    const before = `[${label}](`;
    const url = "https://";
    return replace(
      `${before}${url})`,
      selection ? before.length : 1,
      selection ? before.length + url.length : 1,
    );
  }
  if (format === "code" || format === "codeBlock") {
    const run = Math.max(
      0,
      ...Array.from(selection.matchAll(/`+/g), ([ticks]) => ticks.length),
    );
    if (format === "codeBlock" || selection.includes("\n")) {
      const marker = "`".repeat(Math.max(3, run + 1));
      const before = `${start > 0 && value[start - 1] !== "\n" ? "\n" : ""}${marker}\n`;
      const after = `${selection.endsWith("\n") ? "" : "\n"}${marker}${end < value.length && value[end] !== "\n" ? "\n" : ""}`;
      return replace(
        before + selection + after,
        before.length,
        before.length + selection.length,
      );
    }
    const marker = "`".repeat(run + 1);
    const pad =
      selection.startsWith("`") ||
      selection.endsWith("`") ||
      (selection.startsWith(" ") && selection.endsWith(" "))
        ? " "
        : "";
    const before = marker + pad;
    return replace(
      before + selection + pad + marker,
      before.length,
      before.length + selection.length,
    );
  }
  // Emphasis delimiters must touch non-whitespace on the inside.
  const trimmed = selection.trim();
  if (trimmed) {
    start += selection.indexOf(trimmed);
    end = start + trimmed.length;
    selection = trimmed;
  } else if (selection) {
    start = end;
    selection = "";
  }
  const marker = format === "bold" ? "**" : "*";
  const before = value.slice(0, start).match(/\*+$/)?.[0].length ?? 0;
  const after = value.slice(end).match(/^\*+/)?.[0].length ?? 0;
  // One star adds emphasis, two add strong emphasis, and three combine them.
  const wraps = (count: number) =>
    format === "italic" ? count % 2 === 1 : count >= 2;
  if (wraps(before) && wraps(after)) {
    start -= marker.length;
    end += marker.length;
    return replace(selection);
  }
  return replace(
    marker + selection + marker,
    marker.length,
    marker.length + selection.length,
  );
}

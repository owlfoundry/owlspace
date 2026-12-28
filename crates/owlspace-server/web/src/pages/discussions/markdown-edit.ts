const shortcuts = {
  bold: { keys: "b", code: "KeyB", shift: false },
  italic: { keys: "i", code: "KeyI", shift: false },
  strikethrough: { keys: "x", code: "KeyX", shift: true },
  link: { keys: "k", code: "KeyK", shift: false },
  code: { keys: "e", code: "KeyE", shift: false },
  codeBlock: { keys: "e", code: "KeyE", shift: true },
  quote: { keys: ".>", code: "Period", shift: true },
  list: { keys: "8*", code: "Digit8", shift: true },
  orderedList: { keys: "7&", code: "Digit7", shift: true },
};

export type MarkdownFormat = keyof typeof shortcuts;

export function markdownShortcutLabel(
  format: MarkdownFormat,
  command: boolean,
) {
  const { keys, shift } = shortcuts[format];
  const key = keys.charAt(0).toUpperCase();
  return {
    hint: command
      ? `⌘${shift ? "⇧" : ""}${key}`
      : `Ctrl+${shift ? "Shift+" : ""}${key}`,
    aria: `${command ? "Meta" : "Control"}+${shift ? "Shift+" : ""}${key}`,
  };
}

export function isComposing(event: { isComposing: boolean; keyCode: number }) {
  // Some IMEs report the committing Enter as keyCode 229 after isComposing clears.
  return event.isComposing || event.keyCode === 229;
}

export function markdownShortcut(
  event: KeyboardEvent,
): MarkdownFormat | undefined {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || isComposing(event))
    return;
  const key = event.key.toLowerCase();
  const candidates = (Object.keys(shortcuts) as MarkdownFormat[]).filter(
    (format) => shortcuts[format].shift === event.shiftKey,
  );
  return (
    candidates.find(
      (format) => key.length === 1 && shortcuts[format].keys.includes(key),
    ) ?? candidates.find((format) => shortcuts[format].code === event.code)
  );
}

export function continueMarkdownLine(
  value: string,
  start: number,
  end: number,
) {
  const lineStart = start === 0 ? 0 : value.lastIndexOf("\n", start - 1) + 1;
  const lineBreak = value.indexOf("\n", start);
  const lineEnd = lineBreak === -1 ? value.length : lineBreak;
  const line = value.slice(lineStart, lineEnd);
  const prefix = line.match(/^([\t ]*)(?:[-*]|(\d{1,9})\.|>)(?:[\t ]+|$)/);
  if (!prefix || start < lineStart + prefix[0].length || end > lineEnd) return;
  if (!line.slice(prefix[0].length).trim()) {
    return {
      value: value.slice(0, lineStart) + value.slice(lineEnd),
      start: lineStart,
      end: lineStart,
    };
  }
  const marker =
    prefix[2] === undefined
      ? prefix[0].trimEnd()
      : `${prefix[1] ?? ""}${Number(prefix[2]) + 1}.`;
  const next = `\n${marker} `;
  const caret = start + next.length;
  return {
    value: value.slice(0, start) + next + value.slice(end),
    start: caret,
    end: caret,
  };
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
  const marker =
    format === "strikethrough" ? "~~" : format === "bold" ? "**" : "*";
  const before = value.slice(0, start);
  const after = value.slice(end);
  // An odd run of stars carries italic, including when combined with bold.
  const wrapped =
    format === "italic"
      ? (before.match(/\*+$/)?.[0].length ?? 0) % 2 === 1 &&
        (after.match(/^\*+/)?.[0].length ?? 0) % 2 === 1
      : before.endsWith(marker) && after.startsWith(marker);
  if (wrapped) {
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

import {
  useLayoutEffect,
  useRef,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Button, Icon } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { usesCommandKey } from "../../platform/platform";
import {
  continueMarkdownLine,
  formatMarkdown,
  isComposing,
  markdownShortcut,
  markdownShortcutLabel,
  type MarkdownFormat,
} from "./markdown-edit";

const groups: {
  id: string;
  formats: { name: MarkdownFormat; glyph: ReactNode }[];
}[] = [
  {
    id: "emphasis",
    formats: [
      { name: "bold", glyph: <strong>B</strong> },
      { name: "italic", glyph: <em>I</em> },
      { name: "strikethrough", glyph: <s>S</s> },
    ],
  },
  {
    id: "outline",
    formats: [
      { name: "link", glyph: <Icon name="link" /> },
      { name: "list", glyph: <Icon name="list" /> },
      { name: "orderedList", glyph: <Icon name="orderedList" /> },
    ],
  },
  {
    id: "blocks",
    formats: [
      { name: "quote", glyph: <Icon name="quote" /> },
      { name: "code", glyph: <Icon name="code" /> },
      { name: "codeBlock", glyph: <Icon name="codeBlock" /> },
    ],
  },
];

export function useDiscussionFormatting(
  value: string,
  change: (_value: string) => void,
  locked: boolean,
) {
  const { t } = useLocale();
  const command = usesCommandKey();
  const textarea = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const selection = useRef<
    | (ReturnType<typeof formatMarkdown> & {
        direction: HTMLTextAreaElement["selectionDirection"];
      })
    | null
  >(null);
  useLayoutEffect(() => {
    const next = selection.current;
    selection.current = null;
    if (!next || next.value !== value) return;
    textarea.current?.setSelectionRange(next.start, next.end, next.direction);
  }, [value]);

  function commit(
    input: HTMLTextAreaElement,
    next: ReturnType<typeof formatMarkdown>,
  ) {
    if (next.value.length > input.maxLength) return;
    selection.current = { ...next, direction: input.selectionDirection };
    change(next.value);
  }
  function apply(format: MarkdownFormat) {
    const input = textarea.current;
    if (!input || locked || composing.current) return;
    input.focus({ preventScroll: true });
    commit(
      input,
      formatMarkdown(
        input.value,
        input.selectionStart,
        input.selectionEnd,
        format,
      ),
    );
  }
  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (composing.current || isComposing(event.nativeEvent)) return true;
    const format = markdownShortcut(event.nativeEvent);
    if (format) {
      // The window-level command palette also listens for Command/Control+K.
      event.preventDefault();
      apply(format);
      return true;
    }
    if (
      !locked &&
      event.key === "Enter" &&
      event.shiftKey &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey
    ) {
      const input = event.currentTarget;
      const next = continueMarkdownLine(
        input.value,
        input.selectionStart,
        input.selectionEnd,
      );
      if (next) {
        event.preventDefault();
        commit(input, next);
        return true;
      }
    }
    return false;
  }

  return {
    textarea: {
      ref: textarea,
      onCompositionStart: () => {
        composing.current = true;
      },
      onCompositionEnd: () => {
        composing.current = false;
      },
    },
    onKeyDown,
    tools: (
      <div
        className="discussion-format-tools"
        role="group"
        aria-label={t("composer.formatting")}
      >
        {groups.map(({ id, formats }) => (
          <div className="discussion-format-group" key={id}>
            {formats.map(({ name, glyph }) => {
              const nameLabel = t(`composer.format.${name}`);
              const shortcut = markdownShortcutLabel(name, command);
              return (
                <Button
                  key={name}
                  variant="quiet"
                  className="discussion-editor-button"
                  aria-label={nameLabel}
                  aria-keyshortcuts={shortcut.aria}
                  tooltip={`${nameLabel} (${shortcut.hint})`}
                  disabled={locked}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => apply(name)}
                >
                  {glyph}
                </Button>
              );
            })}
          </div>
        ))}
      </div>
    ),
  };
}

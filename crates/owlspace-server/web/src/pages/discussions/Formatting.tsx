import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Button, Icon } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { desktopQuery } from "../../platform/platform";
import {
  formatMarkdown,
  isComposing,
  markdownShortcut,
  type MarkdownFormat,
} from "./markdown-edit";

type FormatButton = {
  name: MarkdownFormat;
  glyph: ReactNode;
  shortcut?: string;
};
const groups: { id: string; formats: readonly FormatButton[] }[] = [
  {
    id: "emphasis",
    formats: [
      { name: "bold", glyph: <strong>B</strong>, shortcut: "Control+B Meta+B" },
      { name: "italic", glyph: <em>I</em>, shortcut: "Control+I Meta+I" },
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

const formattingQuery = `${desktopQuery} and (min-height: 500px) and (pointer: fine)`;
function observeViewport(update: () => void) {
  const viewport = window.matchMedia(formattingQuery);
  viewport.addEventListener("change", update);
  return () => viewport.removeEventListener("change", update);
}

export function useComposerFormattingDefault() {
  return useSyncExternalStore(
    observeViewport,
    () => window.matchMedia(formattingQuery).matches,
    () => false,
  );
}

export function useDiscussionFormatting(
  value: string,
  change: (_value: string) => void,
  locked: boolean,
  defaultOpen = false,
) {
  const { t } = useLocale();
  const id = useId();
  const [override, setOpen] = useState<boolean>();
  const open = override ?? defaultOpen;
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

  function apply(format: MarkdownFormat) {
    const input = textarea.current;
    if (!input || locked || composing.current) return;
    const next = formatMarkdown(
      input.value,
      input.selectionStart,
      input.selectionEnd,
      format,
    );
    input.focus({ preventScroll: true });
    if (next.value.length > input.maxLength) return;
    selection.current = { ...next, direction: input.selectionDirection };
    change(next.value);
  }
  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (composing.current || isComposing(event.nativeEvent)) return true;
    const format = markdownShortcut(event);
    if (!format) return false;
    event.preventDefault();
    apply(format);
    return true;
  }
  const label = t("composer.formatting");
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
    toggle: (
      <Button
        variant="quiet"
        className="discussion-editor-button discussion-format-toggle"
        aria-label={label}
        tooltip={label}
        aria-expanded={open}
        aria-controls={id}
        disabled={locked}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => setOpen(!open)}
      >
        <span aria-hidden="true">Aa</span>
      </Button>
    ),
    tools: (
      <div
        className="discussion-format-tools"
        id={id}
        role="group"
        aria-label={label}
        hidden={!open}
      >
        {groups.map(({ id, formats }) => (
          <div className="discussion-format-group" key={id}>
            {formats.map(({ name, glyph, shortcut }) => {
              const nameLabel = t(`composer.format.${name}`);
              return (
                <Button
                  key={name}
                  variant="quiet"
                  className="discussion-editor-button"
                  aria-label={nameLabel}
                  aria-keyshortcuts={shortcut}
                  tooltip={nameLabel}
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

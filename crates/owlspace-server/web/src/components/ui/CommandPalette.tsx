import {
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { useLocale } from "../../i18n/provider";
import { Dialog, Input, Kbd } from "./index";
import { Icon, type IconName } from "./Icon";
import { isComposingKey } from "./ime";

export type Command = {
  label: string;
  scope: string;
  icon?: IconName;
  detail?: string | undefined;
  run: (_query: string) => void;
};

export function CommandPalette({
  open,
  close,
  commands,
  initialQuery = "",
  status,
}: {
  open: boolean;
  close: () => void;
  commands: Command[];
  initialQuery?: string;
  status?: ReactNode;
}) {
  const { t } = useLocale();
  const input = useRef<HTMLInputElement>(null);
  return (
    <Dialog
      open={open}
      close={close}
      title={t("nav.search")}
      initialFocus={input}
      kind="command-palette"
    >
      {open && (
        <CommandSearch
          input={input}
          commands={commands}
          close={close}
          initialQuery={initialQuery}
          status={status}
        />
      )}
    </Dialog>
  );
}

function CommandSearch({
  input,
  commands,
  close,
  initialQuery,
  status,
}: {
  input: RefObject<HTMLInputElement | null>;
  commands: Command[];
  close: () => void;
  initialQuery: string;
  status?: ReactNode;
}) {
  const { t } = useLocale();
  const [query, setQuery] = useState(initialQuery);
  const [picked, setPicked] = useState(0);
  const listId = useId();
  const list = useRef<HTMLDivElement>(null);
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const groups = new Map<string, { command: Command; index: number }[]>();
  const matches = commands.filter(({ label, scope, detail }) => {
    const text = `${label} ${scope} ${detail ?? ""}`.toLowerCase();
    return terms.every((term) => text.includes(term));
  });
  const indexed: Command[] = [];
  for (const command of matches) {
    const entries = groups.get(command.scope) ?? [];
    entries.push({ command, index: 0 });
    groups.set(command.scope, entries);
  }
  for (const entries of groups.values()) {
    for (const entry of entries) {
      entry.index = indexed.length;
      indexed.push(entry.command);
    }
  }
  const index = Math.min(picked, Math.max(indexed.length - 1, 0));
  const optionId = `${listId}-${index}`;
  useEffect(() => {
    const parent = list.current;
    const option = document.getElementById(optionId);
    if (!option || !parent) return;
    if (index === 0) {
      parent.scrollTop = 0;
      return;
    }
    const area = parent.getBoundingClientRect();
    const row = option.getBoundingClientRect();
    if (row.top < area.top) parent.scrollTop -= area.top - row.top;
    else if (row.bottom > area.bottom)
      parent.scrollTop += row.bottom - area.bottom;
  }, [index, optionId]);
  const run = (command: Command) => {
    close();
    command.run(query);
  };
  return (
    <>
      <Input
        ref={input}
        className="command-input"
        aria-label={t("commandPalette.searchNavigation")}
        placeholder={t("commandPalette.searchPagesAndWorkspaces")}
        value={query}
        onChange={(event) => {
          setQuery(event.target.value);
          setPicked(0);
          if (list.current) list.current.scrollTop = 0;
        }}
        role="combobox"
        aria-expanded="true"
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={indexed.length ? optionId : undefined}
        onKeyDown={(event) => {
          if (isComposingKey(event) || !indexed.length) return;
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            const delta = event.key === "ArrowDown" ? 1 : -1;
            setPicked((index + delta + indexed.length) % indexed.length);
          } else if (event.key === "Enter") {
            event.preventDefault();
            const command = indexed[index];
            if (command) run(command);
          }
        }}
      />
      <div className="command-list" ref={list}>
        {status}
        <div
          id={listId}
          role="listbox"
          aria-label={t("commandPalette.navigationResults")}
        >
          {[...groups].map(([group, entries], groupIndex) => (
            <div
              className="command-group"
              role="group"
              key={group}
              aria-labelledby={`${listId}-group-${groupIndex}`}
            >
              <div
                className="command-group-title"
                id={`${listId}-group-${groupIndex}`}
              >
                {group}
              </div>
              {entries.map(({ command, index: i }) => (
                <div
                  key={`${command.scope}:${command.label}:${i}`}
                  role="option"
                  className="command-option"
                  id={`${listId}-${i}`}
                  aria-selected={i === index}
                  onPointerMove={(event) => {
                    if (event.pointerType === "mouse") setPicked(i);
                  }}
                  onClick={() => run(command)}
                >
                  <Icon name={command.icon ?? "chevron"} />
                  <div className="command-option-copy">
                    <strong>
                      <bdi>{command.label}</bdi>
                    </strong>
                    {command.detail && (
                      <small>
                        <bdi>{command.detail}</bdi>
                      </small>
                    )}
                  </div>
                </div>
              ))}
            </div>
          ))}
        </div>
        {!indexed.length && !status && (
          <p className="muted command-empty">
            {t("commandPalette.noMatchingDestinations")}
          </p>
        )}
      </div>
      <footer className="row muted command-keys">
        <Kbd>↑</Kbd>
        <Kbd>↓</Kbd> {t("commandPalette.navigate")}{" "}
        <Kbd>{t("commandPalette.enter")}</Kbd> {t("commandPalette.open")}
      </footer>
    </>
  );
}

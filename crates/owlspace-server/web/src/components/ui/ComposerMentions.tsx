import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentPropsWithRef,
  type ReactNode,
  type RefObject,
} from "react";
import { useLocale } from "../../i18n/provider";
import { mentionKey, type MentionRef } from "../../api/discussion-identity";
import { AgentLabel } from "../AgentLabel";
import { Button } from "./Button";
import { Icon } from "./Icon";
import { isComposingKey } from "./ime";
import {
  mentionEnd,
  mentionQuery,
  rebaseMentions,
  type MentionAnchor,
  type MentionQuery,
} from "./mention-text";

export type MentionChoice = MentionRef & { label: string; icon: ReactNode };

export function useComposerMentions({
  field,
  value,
  change,
  selected,
  select,
  choices,
  disabled,
}: {
  field: RefObject<HTMLTextAreaElement | null>;
  value: string;
  change: (_value: string) => void;
  selected: readonly MentionAnchor[];
  select: (_value: MentionAnchor[]) => void;
  choices: readonly MentionChoice[];
  disabled: boolean;
}) {
  const { t } = useLocale();
  const id = useId();
  const list = useRef<HTMLUListElement>(null);
  const restoreCaret = useRef<number | null>(null);
  const [range, setRange] = useState<MentionQuery | null>(null);
  const [dismissed, setDismissed] = useState<MentionQuery | null>(null);
  const [active, setActive] = useState(0);
  const available = choices.filter(
    (item) => !selected.some((ref) => mentionKey(ref) === mentionKey(item)),
  );
  const matching =
    range && !disabled
      ? available.filter(({ label }) =>
          label.toLocaleLowerCase().includes(range.prefix.toLocaleLowerCase()),
        )
      : [];
  const current = Math.min(active, matching.length - 1);
  const open = current >= 0;
  const labelFor = (item: MentionRef & { label: string }) =>
    item.kind === "agent"
      ? t("identity.agentName", { name: item.label })
      : item.label;

  useLayoutEffect(() => {
    const next = restoreCaret.current;
    if (next === null) return;
    restoreCaret.current = null;
    field.current?.setSelectionRange(next, next);
  }, [field, value]);
  useLayoutEffect(() => {
    if (open)
      list.current?.children[current]?.scrollIntoView?.({ block: "nearest" });
  }, [open, current]);

  function track(input: HTMLTextAreaElement, typed: boolean) {
    const text = input.value;
    const next = typed
      ? rebaseMentions(value, text, selected, input.selectionEnd)
      : selected;
    const query = mentionQuery(
      text,
      input.selectionStart,
      input.selectionEnd,
      next,
    );
    const ignored =
      !typed &&
      dismissed &&
      query &&
      query.start === dismissed.start &&
      query.prefix === dismissed.prefix;
    if (typed) {
      select([...next]);
      change(text);
      setDismissed(null);
    } else if (!ignored) {
      setDismissed(null);
    }
    setRange(ignored ? null : query);
    setActive(0);
  }

  function choose(item: MentionChoice) {
    if (!range) return;
    const before = value.slice(0, range.start);
    const prefix = before && !/[\s([{“‘,，:：]$/u.test(before) ? " " : "";
    const after = value.slice(range.end);
    const suffix = /^\s/u.test(after) ? "" : " ";
    const next = `${before}${prefix}@${item.label}${suffix}${after}`;
    const limit = field.current?.maxLength;
    if (limit != null && limit >= 0 && next.length > limit) return;
    const start = before.length + prefix.length;
    select([
      ...rebaseMentions(value, next, selected),
      { kind: item.kind, id: item.id, label: item.label, start },
    ]);
    restoreCaret.current = start + item.label.length + 2;
    change(next);
    setRange(null);
    setDismissed(null);
    field.current?.focus();
  }

  function remove(item: MentionAnchor) {
    const end = mentionEnd(item);
    const after = value.charAt(end) === " " ? end + 1 : end;
    const next = value.slice(0, item.start) + value.slice(after);
    select(
      rebaseMentions(
        value,
        next,
        selected.filter((ref) => mentionKey(ref) !== mentionKey(item)),
        item.start,
      ),
    );
    restoreCaret.current = item.start;
    change(next);
    field.current?.focus();
  }

  const textarea: ComponentPropsWithRef<"textarea"> = {
    onChange: ({ currentTarget }) => track(currentTarget, true),
    onSelect: ({ currentTarget }) => track(currentTarget, false),
    onBlur: () => setRange(null),
    "aria-autocomplete": "list",
    "aria-controls": open ? id : undefined,
    "aria-activedescendant": open ? `${id}-${current}` : undefined,
  };
  function onKeyDown(event: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (
      !open ||
      isComposingKey(event) ||
      event.shiftKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.altKey
    )
      return false;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((current + step + matching.length) % matching.length);
    } else if (event.key === "Enter" || event.key === "Tab") {
      const item = matching[current];
      if (item) choose(item);
    } else if (event.key === "Escape") {
      setDismissed(range);
      setRange(null);
    } else return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  }

  return {
    textarea,
    onKeyDown,
    close: () => setRange(null),
    edit(next: string) {
      select(rebaseMentions(value, next, selected));
      change(next);
    },
    popup: open && (
      <ul
        ref={list}
        className="composer-mention-list"
        role="listbox"
        id={id}
        aria-label={t("chat.mentions")}
      >
        {matching.map((item, index) => (
          <li
            key={mentionKey(item)}
            id={`${id}-${index}`}
            role="option"
            aria-selected={current === index}
            aria-label={labelFor(item)}
            onMouseDown={(event) => event.preventDefault()}
            onPointerMove={() => setActive(index)}
            onClick={() => choose(item)}
          >
            {item.icon}
            <bdi>{item.label}</bdi>
            {item.kind === "agent" ? (
              <AgentLabel />
            ) : (
              <span
                className="composer-mention-kind"
                role="img"
                title={t("chat.authorMember")}
                aria-label={t("chat.authorMember")}
              >
                <Icon name="user" />
              </span>
            )}
          </li>
        ))}
      </ul>
    ),
    button: (
      <Button
        variant="quiet"
        className="discussion-editor-button composer-mention"
        icon={<Icon name="mention" />}
        aria-label={t("composer.mentionSomeone")}
        title={t(
          available.length
            ? "composer.mentionSomeone"
            : "composer.noMentionTargets",
        )}
        disabled={disabled || !available.length}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => {
          const input = field.current;
          if (!input) return;
          if (open) {
            setDismissed(range);
            setRange(null);
          } else {
            input.focus();
            setActive(0);
            setRange(
              mentionQuery(
                value,
                input.selectionStart,
                input.selectionEnd,
                selected,
              ) ?? {
                start: input.selectionStart,
                end: input.selectionEnd,
                prefix: "",
              },
            );
          }
        }}
      />
    ),
    chips: selected.length > 0 && (
      <div className="picker-chips" aria-label={t("chat.mentions")}>
        {selected.map((item) => (
          <button
            className="picker-chip"
            type="button"
            key={mentionKey(item)}
            disabled={disabled}
            aria-label={t("chat.removeMention", { name: labelFor(item) })}
            onClick={() => remove(item)}
          >
            <span>
              @<bdi>{item.label}</bdi>
            </span>
            {item.kind === "agent" && <AgentLabel />}
            <Icon name="close" />
          </button>
        ))}
      </div>
    ),
  };
}

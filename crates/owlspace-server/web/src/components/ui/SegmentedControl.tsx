import { Tooltip } from "./Tooltip";
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { useFieldLabel } from "./Field";

export type Segment<T extends string> = {
  value: T;
  label: string;
  icon?: ReactNode;
  count?: number;
  disabled?: boolean;
};

export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  defaultValue,
  onChange,
  compact = false,
  variant = "segmented",
  name,
  disabled,
}: {
  label?: string;
  options: readonly Segment<T>[];
  value?: T;
  defaultValue?: T;
  onChange?: (_value: T) => void;
  compact?: boolean;
  variant?: "segmented" | "chips";
  name?: string;
  disabled?: boolean;
}) {
  const context = useFieldLabel();
  const first = options.find((option) => !option.disabled)?.value;
  const [draft, setDraft] = useState(defaultValue);
  const candidate = value ?? draft;
  const selected = options.some(
    (option) => option.value === candidate && !option.disabled,
  )
    ? candidate
    : first;
  useEffect(() => {
    if (
      draft !== undefined &&
      !options.some((option) => option.value === draft && !option.disabled)
    )
      setDraft(undefined);
  }, [draft, options]);
  const group = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const form = group.current?.closest("form");
    const reset = () => setDraft(defaultValue);
    form?.addEventListener("reset", reset);
    return () => form?.removeEventListener("reset", reset);
  }, [defaultValue]);
  function select(next: T) {
    if (next === selected) return;
    if (value === undefined) setDraft(next);
    onChange?.(next);
  }
  function keyboard(event: KeyboardEvent<HTMLButtonElement>, current: T) {
    const enabled = options.filter((option) => !option.disabled);
    const index = enabled.findIndex((option) => option.value === current);
    const rtl = event.currentTarget.matches(":dir(rtl)");
    const delta =
      event.key === "ArrowLeft"
        ? rtl
          ? 1
          : -1
        : event.key === "ArrowRight"
          ? rtl
            ? -1
            : 1
          : event.key === "ArrowUp"
            ? -1
            : 1;
    if (
      ![
        "Home",
        "End",
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "ArrowDown",
      ].includes(event.key)
    )
      return;
    const next =
      event.key === "Home"
        ? enabled[0]
        : event.key === "End"
          ? enabled.at(-1)
          : enabled[(index + delta + enabled.length) % enabled.length];
    if (!next) return;
    event.preventDefault();
    select(next.value);
    const buttons =
      group.current?.querySelectorAll<HTMLButtonElement>("button:enabled");
    buttons?.[enabled.indexOf(next)]?.focus();
  }
  return (
    <div
      ref={group}
      className="segmented"
      data-compact={compact}
      data-variant={variant}
      role="radiogroup"
      aria-label={label}
      aria-labelledby={label ? undefined : context["aria-labelledby"]}
      aria-describedby={context["aria-describedby"]}
    >
      {name && (
        <input
          type="hidden"
          name={name}
          value={selected ?? ""}
          disabled={disabled}
        />
      )}
      {options.map((option) => (
        <Tooltip text={compact ? option.label : undefined} key={option.value}>
          <button
            type="button"
            role="radio"

            aria-checked={selected === option.value}
            tabIndex={
              selected === option.value || (!selected && option.value === first)
                ? 0
                : -1
            }
            disabled={disabled || option.disabled}
            onClick={() => select(option.value)}
            onFocus={({ currentTarget }) =>
              currentTarget.scrollIntoView({
                inline: "nearest",
                block: "nearest",
              })
            }
            onKeyDown={(event) => keyboard(event, option.value)}
          >
            {option.icon}
            <span className={compact ? "sr-only" : undefined}>
              {option.label}
            </span>
            {option.count !== undefined && (
              <span className="segment-count">{option.count}</span>
            )}
          </button>
        </Tooltip>
      ))}
    </div>
  );
}

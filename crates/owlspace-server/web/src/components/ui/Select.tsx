import { Tooltip } from "./Tooltip";
import { isComposingKey } from "./ime";
import { useLocale } from "../../i18n/provider";
import {
  Children,
  Fragment,
  isValidElement,
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { useFieldLabel, type ControlSize } from "./Field";
import { Icon } from "./Icon";

export type Choice = {
  value: string;
  label: string;
  icon?: ReactNode;
  presentation?: ReactNode;
  description?: ReactNode;
  keywords?: string;
  group?: string;
  disabled?: boolean;
};

type OptionProps = Omit<Choice, "value" | "label"> & {
  children: ReactNode;
  value?: string | number;
};

// Declarative choices are data, never native form elements.
export function Option(_props: OptionProps) {
  return null;
}
export function OptionGroup(_props: { label: string; children: ReactNode }) {
  return null;
}

function text(node: ReactNode): string {
  return Children.toArray(node)
    .map((part) => {
      if (isValidElement<{ children?: ReactNode }>(part))
        return text(part.props.children);
      return typeof part === "string" || typeof part === "number"
        ? String(part)
        : "";
    })
    .join("");
}

function choices(node: ReactNode, group?: string): Choice[] {
  return Children.toArray(node).flatMap((part): Choice[] => {
    if (!isValidElement<OptionProps & { label?: string }>(part)) return [];
    if (part.type === Fragment) return choices(part.props.children, group);
    if (part.type === OptionGroup)
      return choices(part.props.children, part.props.label);
    if (part.type !== Option) return [];
    const { children, value, ...details } = part.props;
    const label = text(children).trim().replace(/\s+/g, " ");
    return [
      {
        ...details,
        label,
        value: String(value ?? label),
        ...(group ? { group } : {}),
      },
    ];
  });
}

type Common = {
  options?: readonly Choice[] | undefined;
  children?: ReactNode;
  disabled?: boolean | undefined;
  className?: string | undefined;
  placeholder?: string | undefined;
  "aria-label"?: string | undefined;
  "aria-describedby"?: string | undefined;
  icon?: ReactNode;
  align?: "start" | "end";
  controlSize?: ControlSize;
  footer?: ReactNode;
  triggerContent?: ReactNode;
  triggerTooltip?: string | undefined;
  pending?: boolean;
  addLabel?: string;
};

type Single = Common & {
  // Supply selected choices in `options`; load the full menu only while open.
  loadOptions?: (() => readonly Choice[]) | undefined;
  value?: string | number | undefined;
  defaultValue?: string | number | undefined;
  onValueChange?: (_value: string) => void;
  name?: string;
  required?: boolean;
};

type Multiple = Common & {
  values: readonly string[];
  onValuesChange: (_values: string[]) => void;
};

export function Select(props: Single) {
  return <SinglePicker {...props} />;
}
export function Combobox(props: Single) {
  return <SinglePicker {...props} searchLargeLists />;
}

function SinglePicker({
  searchLargeLists = false,
  ...props
}: Single & { searchLargeLists?: boolean }) {
  const { value, defaultValue, name, required, onValueChange, disabled } =
    props;
  const options = props.options ?? choices(props.children);
  const initial = defaultValue === undefined ? undefined : String(defaultValue);
  const [draft, setDraft] = useState(initial);
  const [invalid, setInvalid] = useState(false);
  const carrier = useRef<HTMLInputElement>(null);
  const first = options.find((option) => !option.disabled)?.value;
  const selected =
    value === undefined
      ? options.some((option) => option.value === draft)
        ? draft
        : first
      : String(value);
  const item = options.find((option) => option.value === selected);
  const values = selected === undefined ? [] : [selected];
  useEffect(() => {
    const form = carrier.current?.form;
    const reset = () => {
      setDraft(initial);
      setInvalid(false);
    };
    form?.addEventListener("reset", reset);
    return () => form?.removeEventListener("reset", reset);
  }, [initial]);
  return (
    <Picker
      {...props}
      options={options}
      values={values}
      searchable={
        searchLargeLists && (options.length > 5 || !!props.loadOptions)
      }
      required={Boolean(required)}
      invalid={invalid && !selected}
      triggerLabel={item?.label}
      selectedIcon={item?.icon}
      selectedPresentation={item?.presentation}
      choose={(next) => {
        setInvalid(false);
        if (next === selected) return;
        if (value === undefined) setDraft(next);
        onValueChange?.(next);
      }}
      carrier={(trigger) =>
        name || required ? (
          <input
            ref={carrier}
            className="sr-only"
            type={required ? "text" : "hidden"}
            name={item?.disabled ? undefined : name}
            value={selected ?? ""}
            onChange={() => {}}
            required={required}
            disabled={disabled}
            tabIndex={-1}
            aria-hidden="true"
            onInvalid={(event) => {
              event.preventDefault();
              setInvalid(true);
              trigger.current?.focus();
            }}
          />
        ) : null
      }
    />
  );
}

export function MultiSelect({
  showChips = true,
  ...props
}: Multiple & { closeOnChoose?: boolean; showChips?: boolean }) {
  const { values, onValuesChange } = props;
  const options = props.options ?? choices(props.children);
  return (
    <Picker
      {...props}
      options={options}
      values={values}
      searchable
      multiple
      remove={
        showChips
          ? (value) =>
              onValuesChange(values.filter((selected) => selected !== value))
          : undefined
      }
      choose={(value) =>
        onValuesChange(
          values.includes(value)
            ? values.filter((selected) => selected !== value)
            : [...values, value],
        )
      }
    />
  );
}

function Picker({
  options,
  values,
  searchable,
  multiple,
  closeOnChoose,
  choose,
  remove,
  carrier,
  disabled,
  className = "",
  controlSize,
  placeholder,
  icon,
  selectedIcon,
  selectedPresentation,
  footer,
  loadOptions,
  triggerLabel,
  triggerContent,
  triggerTooltip,
  pending,
  addLabel,
  required,
  invalid,
  align = "start",
  ...props
}: Common & {
  options: readonly Choice[];
  loadOptions?: (() => readonly Choice[]) | undefined;
  values: readonly string[];
  searchable?: boolean;
  multiple?: boolean;
  closeOnChoose?: boolean;
  choose: (_value: string) => void;
  remove?: ((_value: string) => void) | undefined;
  carrier?: (_trigger: React.RefObject<HTMLButtonElement | null>) => ReactNode;
  triggerLabel?: string | undefined;
  selectedIcon?: ReactNode;
  selectedPresentation?: ReactNode;
  required?: boolean;
  invalid?: boolean | undefined;
}) {
  const { t } = useLocale();
  const id = useId();
  const label = useFieldLabel();
  const explicitLabel = props["aria-label"];
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState<string>();
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const panel = useRef<HTMLDivElement>(null);
  const floating = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const menuOpen = open && !disabled;
  const anchored =
    menuOpen &&
    CSS.supports("position-area: block-end span-inline-end") &&
    typeof HTMLElement.prototype.showPopover === "function";
  const tokens = searchable
    ? query.trim().toLocaleLowerCase().split(/\s+/)
    : [];
  const shown = (menuOpen ? (loadOptions?.() ?? options) : []).filter(
    (option) => {
      const content =
        `${option.label} ${option.keywords ?? ""} ${option.group ?? ""}`.toLocaleLowerCase();
      return tokens.every((token) => content.includes(token));
    },
  );
  const enabled = shown.filter((option) => !option.disabled);
  const focused =
    enabled.find((option) => option.value === active) ?? enabled[0];
  const activeId = focused
    ? `${id}-option-${shown.indexOf(focused)}`
    : undefined;

  useEffect(() => {
    if (!menuOpen) return;
    const source = trigger.current;
    if (anchored && source && !floating.current?.matches(":popover-open"))
      floating.current?.showPopover({ source });
    (search.current ?? panel.current)?.focus({ preventScroll: true });
    function dismiss(event: Event) {
      if (event.target instanceof Node && !root.current?.contains(event.target))
        setOpen(false);
    }
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("focusin", dismiss);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("focusin", dismiss);
    };
  }, [anchored, menuOpen, searchable]);

  useEffect(() => {
    if (activeId)
      document.getElementById(activeId)?.scrollIntoView({ block: "nearest" });
  }, [activeId]);

  function show(last = false, from = trigger.current) {
    opener.current = from;
    setQuery("");
    const available = options.filter((option) => !option.disabled);
    setActive(
      (
        available.find((option) => values.includes(option.value)) ??
        (last ? available.at(-1) : available[0])
      )?.value,
    );
    setOpen(true);
  }
  function close() {
    setOpen(false);
    (opener.current ?? trigger.current)?.focus({ preventScroll: true });
  }
  function accept(value: string) {
    if (pending) return;
    if (!multiple || closeOnChoose) close();
    choose(value);
  }
  function keyboard(event: KeyboardEvent) {
    if (isComposingKey(event)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (
      event.target instanceof Element &&
      event.target.closest(".picker-footer")
    ) {
      return;
    } else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
      if (
        searchable &&
        (event.key === "Home" || event.key === "End") &&
        !event.ctrlKey &&
        !event.metaKey
      )
        return;
      event.preventDefault();
      const index = focused ? enabled.indexOf(focused) : -1;
      const next =
        event.key === "Home"
          ? 0
          : event.key === "End"
            ? enabled.length - 1
            : (index + (event.key === "ArrowUp" ? -1 : 1) + enabled.length) %
              enabled.length;
      setActive(enabled[next]?.value);
    } else if (event.key === "Enter" || (!searchable && event.key === " ")) {
      event.preventDefault();
      if (focused) accept(focused.value);
    } else if (
      !searchable &&
      event.key.length === 1 &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey
    ) {
      const index = focused ? enabled.indexOf(focused) : -1;
      const ordered = [
        ...enabled.slice(index + 1),
        ...enabled.slice(0, index + 1),
      ];
      const match = ordered.find((option) =>
        option.label
          .toLocaleLowerCase()
          .startsWith(event.key.toLocaleLowerCase()),
      );
      if (match) setActive(match.value);
    }
  }

  const visibleLabel =
    multiple && values.length
      ? t("select.selectionCount", { count: values.length })
      : (triggerLabel ?? placeholder ?? t("select.chooseAnOption"));
  const labelledBy = explicitLabel
    ? undefined
    : label["aria-labelledby"]
      ? `${label["aria-labelledby"]} ${id}-value`
      : undefined;
  const describedBy =
    [
      props["aria-describedby"] ?? label["aria-describedby"],
      invalid ? `${id}-error` : undefined,
    ]
      .filter(Boolean)
      .join(" ") || undefined;
  return (
    <div
      className={`picker ${controlSize ? `control--${controlSize}` : ""} ${className}`}
      data-align={align}
      data-add={addLabel ? true : undefined}
      ref={root}
    >
      {remove && triggerContent === undefined && values.length > 0 && (
        <div className="picker-chips">
          {values.map((value) => {
            const item = options.find((option) => option.value === value);
            return (
              <button
                className="picker-chip"
                key={value}
                type="button"
                disabled={disabled}
                aria-label={t("common.removeNamed", {
                  name: item?.label ?? value,
                })}
                onClick={() => {
                  trigger.current?.focus();
                  remove(value);
                }}
              >
                {item?.icon}
                <span>{item?.presentation ?? item?.label ?? value}</span>
                <Icon name="close" />
              </button>
            );
          })}
        </div>
      )}
      <Tooltip text={triggerTooltip} describe>
        <button
          ref={trigger}
          className="control picker-trigger"
          type="button"
          disabled={disabled}
          aria-label={
            explicitLabel ? `${explicitLabel}: ${visibleLabel}` : undefined
          }
          aria-labelledby={labelledBy}
          aria-describedby={describedBy}
          aria-haspopup="listbox"
          aria-expanded={menuOpen}
          aria-controls={menuOpen ? `${id}-list` : undefined}
          aria-invalid={invalid || undefined}
          onClick={() => (menuOpen ? close() : show())}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              show(event.key === "ArrowUp");
            }
          }}
        >
          {triggerContent === undefined && (selectedIcon ?? icon)}
          <span id={`${id}-value`} className="picker-trigger-value">
            {triggerContent ?? selectedPresentation ?? visibleLabel}
          </span>
          <Icon name="chevron" className="picker-chevron" />
        </button>
      </Tooltip>
      {addLabel && (
        <Tooltip text={addLabel}>
          <button
            type="button"
            className="picker-add"
            aria-label={addLabel}
            aria-haspopup="listbox"
            aria-expanded={menuOpen}
            aria-controls={menuOpen ? `${id}-list` : undefined}
            disabled={disabled}
            onClick={(event) =>
              menuOpen ? close() : show(false, event.currentTarget)
            }
          >
            <Icon name="plus" />
          </button>
        </Tooltip>
      )}
      {carrier?.(trigger)}
      {invalid && (
        <small className="picker-error" id={`${id}-error`} role="alert">
          {t("select.chooseAnOption")}
        </small>
      )}
      {menuOpen && (
        <div
          className="picker-panel"
          aria-busy={pending || undefined}
          ref={floating}
          popover={anchored ? "manual" : undefined}
          onKeyDown={keyboard}
        >
          {searchable && (
            <div className="picker-search">
              <Icon name="search" />
              <input
                className="control"
                ref={search}
                role="combobox"
                aria-label={
                  explicitLabel
                    ? t("select.searchNamed", { label: explicitLabel })
                    : t("select.searchOptions2")
                }
                aria-expanded="true"
                aria-autocomplete="list"
                aria-controls={`${id}-list`}
                aria-activedescendant={activeId}
                value={query}
                placeholder={t("select.searchOptions")}
                onChange={({ currentTarget }) => {
                  setQuery(currentTarget.value);
                  setActive(undefined);
                }}
              />
            </div>
          )}
          <div
            className="picker-options"
            role="listbox"
            ref={panel}
            id={`${id}-list`}
            tabIndex={searchable ? undefined : -1}
            aria-label={
              explicitLabel ??
              (label["aria-labelledby"] ? undefined : t("select.options"))
            }
            aria-labelledby={
              explicitLabel ? undefined : label["aria-labelledby"]
            }
            aria-required={required || undefined}
            aria-multiselectable={multiple || undefined}
            aria-activedescendant={searchable ? undefined : activeId}
          >
            {shown.map((item, index) => (
              <Fragment key={item.value}>
                {item.group && item.group !== shown[index - 1]?.group && (
                  <div className="picker-group" role="presentation">
                    {item.group}
                  </div>
                )}
                <div
                  className="picker-option"
                  id={`${id}-option-${index}`}
                  role="option"
                  aria-selected={values.includes(item.value)}
                  aria-disabled={item.disabled || undefined}
                  data-active={item.value === focused?.value}
                  aria-label={item.label}
                  onPointerMove={() => {
                    if (!item.disabled) setActive(item.value);
                  }}
                  onPointerDown={(event) => event.preventDefault()}
                  onClick={() => {
                    if (!item.disabled) accept(item.value);
                  }}
                >
                  {item.icon}
                  <span className="picker-option-copy">
                    <span>{item.presentation ?? item.label}</span>
                    {item.description && <small>{item.description}</small>}
                  </span>
                  {values.includes(item.value) && <Icon name="check" />}
                </div>
              </Fragment>
            ))}
          </div>
          {footer && (
            <div className="picker-footer" onClick={() => close()}>
              {footer}
            </div>
          )}
          {!shown.length && (
            <p className="picker-empty" role="status">
              {query
                ? t("select.noMatchingOptions")
                : t("select.noOptionsAvailable")}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

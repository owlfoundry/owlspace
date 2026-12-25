import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { languageTag } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { Button } from "./Button";
import { useFieldLabel } from "./Field";
import { Icon } from "./Icon";
import {
  addDays,
  addMonths,
  calendarDays,
  dayKey,
  timeValue,
  wallDateTime,
  weekdayIndex,
} from "./calendar";

export function DatePicker({
  name,
  value,
  onValueChange,
  withTime = false,
  utc = false,
  required = false,
  disabled,
}: {
  name: string;
  value?: string;
  onValueChange?: (_value: string) => void;
  withTime?: boolean;
  utc?: boolean;
  required?: boolean;
  disabled?: boolean;
}) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const activeDay = useRef<HTMLButtonElement>(null);
  const moveFocus = useRef(false);
  const { locale, t } = useLocale();
  const fieldLabel = useFieldLabel();
  const [storedValue, setStoredValue] = useState("");
  const [invalid, setInvalid] = useState(false);
  const selected = value ?? storedValue;
  const today = wallDateTime(new Date(), utc).slice(0, 10);
  const [cursor, setCursor] = useState(() => new Date(`${today}T00:00Z`));
  const [date, setDate] = useState("");
  const [hour, setHour] = useState("");
  const [minute, setMinute] = useState("");
  const weekStartsOn = locale === "zh" ? 1 : 0;
  const format = (options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(languageTag(locale), {
      timeZone: "UTC",
      ...options,
    });
  const fullDay = format({ dateStyle: "full" });
  const weekday = format({ weekday: "short" });
  const days = calendarDays(cursor, weekStartsOn);
  const time = timeValue(hour, minute);
  const error = invalid && !selected;
  const labelIds = [fieldLabel["aria-labelledby"], `${id}-value`]
    .filter(Boolean)
    .join(" ");
  const descriptionIds = [
    fieldLabel["aria-describedby"],
    error && `${id}-error`,
  ]
    .filter(Boolean)
    .join(" ");

  useLayoutEffect(() => {
    if (moveFocus.current) {
      moveFocus.current = false;
      activeDay.current?.focus();
    }
  }, [cursor]);

  function openDraft() {
    const [day, clock = "09:00"] = (selected || today).split("T");
    setCursor(new Date(`${day}T00:00Z`));
    setDate(day!);
    setHour(clock.slice(0, 2));
    setMinute(clock.slice(3, 5));
  }

  function commit(next: string) {
    if (value === undefined) setStoredValue(next);
    onValueChange?.(next);
    setInvalid(false);
    panel.current?.hidePopover();
    trigger.current?.focus();
  }

  function moveDay(event: KeyboardEvent<HTMLButtonElement>, day: Date) {
    const daysFromWeekStart = weekdayIndex(day, weekStartsOn);
    const next = (() => {
      switch (event.key) {
        case "ArrowLeft":
          return addDays(day, -1);
        case "ArrowRight":
          return addDays(day, 1);
        case "ArrowUp":
          return addDays(day, -7);
        case "ArrowDown":
          return addDays(day, 7);
        case "Home":
          return addDays(day, -daysFromWeekStart);
        case "End":
          return addDays(day, 6 - daysFromWeekStart);
        case "PageUp":
          return addMonths(day, event.shiftKey ? -12 : -1);
        case "PageDown":
          return addMonths(day, event.shiftKey ? 12 : 1);
        default:
          return null;
      }
    })();
    if (!next) return;
    event.preventDefault();
    moveFocus.current = true;
    setCursor(next);
  }

  const content = selected
    ? format({
        dateStyle: "medium",
        ...(withTime && { timeStyle: "short", hourCycle: "h23" }),
      }).format(new Date(`${selected}${withTime ? "Z" : "T00:00Z"}`))
    : t(withTime ? "datePicker.chooseDateTime" : "datePicker.chooseDate");
  const range = [
    {
      key: "datePicker.hour",
      value: hour,
      set: setHour,
      invalid: timeValue(hour, "0") === null,
    },
    {
      key: "datePicker.minute",
      value: minute,
      set: setMinute,
      invalid: timeValue("0", minute) === null,
    },
  ] as const;

  return (
    <div className="date-picker">
      <button
        ref={trigger}
        type="button"
        className="control date-picker-trigger"
        popoverTarget={id}
        aria-haspopup="dialog"
        aria-labelledby={labelIds}
        aria-describedby={descriptionIds || undefined}
        aria-invalid={error || undefined}
        disabled={disabled}
        data-empty={!selected || undefined}
        onClick={() => {
          if (!panel.current?.matches(":popover-open")) openDraft();
        }}
      >
        <span id={`${id}-value`}>{content}</span>
        <Icon name="calendar" />
      </button>
      <input
        className="sr-only"
        name={name}
        type={required ? "text" : "hidden"}
        value={selected}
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
      {error && (
        <span className="date-picker-error" role="alert" id={`${id}-error`}>
          {t(
            withTime
              ? "datePicker.dateTimeRequired"
              : "datePicker.dateRequired",
          )}
        </span>
      )}
      <div
        id={id}
        ref={panel}
        popover="auto"
        className="date-picker-panel"
        role="dialog"
        aria-labelledby={fieldLabel["aria-labelledby"] ?? `${id}-value`}
        onToggle={(event) => {
          if (event.currentTarget.matches(":popover-open"))
            activeDay.current?.focus();
        }}
      >
        <div className="date-picker-header">
          <Button
            variant="quiet"
            size="sm"
            aria-label={t("datePicker.previousMonth")}
            onClick={() => setCursor(addMonths(cursor, -1))}
          >
            <Icon name="chevron" className="date-picker-prev" />
          </Button>
          <strong id={`${id}-month`} aria-live="polite">
            {format({ month: "long", year: "numeric" }).format(cursor)}
          </strong>
          <Button
            variant="quiet"
            size="sm"
            aria-label={t("datePicker.nextMonth")}
            onClick={() => setCursor(addMonths(cursor, 1))}
          >
            <Icon name="chevron" className="date-picker-next" />
          </Button>
        </div>
        <div
          className="date-picker-days"
          role="group"
          aria-labelledby={`${id}-month`}
        >
          {days.slice(0, 7).map((day) => (
            <span key={dayKey(day)} aria-hidden="true">
              {weekday.format(day)}
            </span>
          ))}
          {days.map((day) => {
            const key = dayKey(day);
            const focused = key === dayKey(cursor);
            return (
              <button
                key={key}
                type="button"
                ref={focused ? activeDay : undefined}
                tabIndex={focused ? 0 : -1}
                aria-label={fullDay.format(day)}
                aria-current={key === today ? "date" : undefined}
                aria-pressed={key === date}
                data-outside={
                  day.getUTCMonth() !== cursor.getUTCMonth() || undefined
                }
                onClick={() => {
                  setDate(key);
                  if (withTime) setCursor(day);
                  else commit(key);
                }}
                onKeyDown={(event) => moveDay(event, day)}
              >
                {day.getUTCDate()}
              </button>
            );
          })}
        </div>
        {withTime && (
          <fieldset className="date-picker-time">
            <legend>
              {t(utc ? "datePicker.utcTime" : "datePicker.localTime")}
            </legend>
            {range.map(({ key, value, set, invalid }) => (
              <label key={key}>
                {t(key)}
                <input
                  className="control"
                  inputMode="numeric"
                  maxLength={2}
                  value={value}
                  aria-invalid={invalid || undefined}
                  onFocus={(event) => event.currentTarget.select()}
                  onChange={(event) =>
                    set(event.currentTarget.value.replace(/\D/g, ""))
                  }
                  onKeyDown={(event) => {
                    if (event.key !== "Enter" || event.nativeEvent.isComposing)
                      return;
                    event.preventDefault();
                    if (time) commit(`${date}T${time}`);
                  }}
                />
              </label>
            ))}
          </fieldset>
        )}
        {((!required && selected) || withTime) && (
          <div className="date-picker-actions">
            {!required && selected && (
              <Button size="sm" variant="quiet" onClick={() => commit("")}>
                {t("datePicker.clear")}
              </Button>
            )}
            {withTime && (
              <Button
                size="sm"
                variant="primary"
                disabled={!time}
                onClick={() => {
                  if (time) commit(`${date}T${time}`);
                }}
              >
                {t("datePicker.apply")}
              </Button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

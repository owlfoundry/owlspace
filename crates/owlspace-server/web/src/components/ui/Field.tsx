import { useLocale } from "../../i18n/provider";
import {
  createContext,
  useContext,
  useId,
  type ComponentPropsWithRef,
  type ReactNode,
  type Ref,
} from "react";
import { Button } from "./Button";
import { Icon } from "./Icon";

const FieldContext = createContext<{ label?: string; hint?: string }>({});

export function useFieldLabel() {
  const { label, hint } = useContext(FieldContext);
  return { "aria-labelledby": label, "aria-describedby": hint };
}

export type ControlSize = "sm" | "md" | "lg" | "full";

export function Input({
  controlSize,
  className = "",
  ...props
}: ComponentPropsWithRef<"input"> & { controlSize?: ControlSize }) {
  const label = useFieldLabel();
  const size = controlSize ? `control--${controlSize}` : "";
  return (
    <input {...label} {...props} className={`control ${size} ${className}`} />
  );
}

export function Textarea(props: ComponentPropsWithRef<"textarea">) {
  const label = useFieldLabel();
  return (
    <textarea
      {...label}
      {...props}
      className={`control ${props.className ?? ""}`}
    />
  );
}

type FieldProps = { label: ReactNode; children: ReactNode; hint?: ReactNode };

export function Field({ label, children, hint }: FieldProps) {
  const id = useId();
  return (
    <div className="field">
      <span id={id}>{label}</span>
      <FieldContext.Provider
        value={hint ? { label: id, hint: `${id}-help` } : { label: id }}
      >
        {children}
      </FieldContext.Provider>
      {hint && <small id={`${id}-help`}>{hint}</small>}
    </div>
  );
}

export function SettingsCard({
  title,
  detail,
  children,
  actions,
  kind = "form",
}: {
  title: ReactNode;
  detail?: ReactNode;
  children: ReactNode;
  actions?: ReactNode;
  kind?: "form" | "collection";
}) {
  const id = useId();
  return (
    <section
      className={`settings-card settings-card--${kind}`}
      aria-labelledby={id}
    >
      <header className="settings-card-head">
        <div>
          <h2 id={id}>{title}</h2>
          {detail && <p>{detail}</p>}
        </div>
        {actions}
      </header>
      <div
        className={`settings-card-content${kind === "form" ? " settings-group" : ""}`}
      >
        {children}
      </div>
    </section>
  );
}

export function SettingRow({ label, hint, children }: FieldProps) {
  const id = useId();
  return (
    <div className="setting-row">
      <div className="setting-row-copy">
        <span id={id}>{label}</span>
        {hint && <small id={`${id}-help`}>{hint}</small>}
      </div>
      <div className="setting-row-control">
        <FieldContext.Provider
          value={hint ? { label: id, hint: `${id}-help` } : { label: id }}
        >
          {children}
        </FieldContext.Provider>
      </div>
    </div>
  );
}

export function FormActions({ children }: { children: ReactNode }) {
  return <div className="form-actions">{children}</div>;
}

export function NumberStepper({
  inputRef,
  name,
  value,
  min = 0,
  max,
  required,
  disabled = false,
  onChange,
  label,
  controlSize,
}: {
  inputRef?: Ref<HTMLInputElement>;
  name?: string;
  value: string;
  min?: number;
  max?: number;
  required?: boolean;
  disabled?: boolean;
  onChange: (_value: string) => void;
  label: string;
  controlSize?: ControlSize;
}) {
  const number = value === "" ? min : Number(value);
  const { t } = useLocale();
  return (
    <div
      className={`number-stepper${controlSize ? ` control--${controlSize}` : ""}`}
    >
      <Button
        aria-label={t("field.decrease", { label })}
        icon={<Icon name="minus" />}
        disabled={disabled || number <= min}
        onClick={() => onChange(String(Math.max(min, number - 1)))}
      />
      <Input
        ref={inputRef}
        aria-label={label}
        type="number"
        disabled={disabled}
        name={name}
        min={min}
        max={max}
        value={value}
        required={required}
        onChange={({ currentTarget }) => onChange(currentTarget.value)}
      />
      <Button
        aria-label={t("field.increase", { label })}
        icon={<Icon name="plus" />}
        disabled={disabled || (max !== undefined && number >= max)}
        onClick={() => onChange(String(number + 1))}
      />
    </div>
  );
}

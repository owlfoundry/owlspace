import type { ButtonHTMLAttributes, ReactNode } from "react";
import { StatusIcon, type StatusKind } from "./StatusIcon";

export type ButtonVariant = "primary" | "secondary" | "quiet" | "decision";

export function buttonClass(variant: ButtonVariant, className = "") {
  return `ui-button ui-button--${variant} ${className}`;
}

export function Button({
  variant = "secondary",
  className,
  type = "button",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: ButtonVariant }) {
  return (
    <button
      type={type}
      className={buttonClass(variant, className)}
      {...props}
    />
  );
}

export function Pill({ children }: { children: ReactNode }) {
  return <span className="ui-pill">{children}</span>;
}

export function Avatar({
  mark,
  name,
  tone,
}: {
  mark: ReactNode;
  name: string;
  tone?: number;
}) {
  return (
    <span className="ui-identity">
      <span
        className="ui-mark ui-mark--human"
        data-avatar-tone={tone}
        aria-hidden="true"
      >
        {mark}
      </span>
      <span>{name}</span>
    </span>
  );
}

export type AgentState = "running" | "ready" | "offline";

export function AgentBadge({
  mark,
  name,
  state,
  statusLabel,
  swatch,
}: {
  mark: ReactNode;
  name: string;
  state: AgentState;
  statusLabel: string;
  swatch?: string;
}) {
  return (
    <span className="ui-identity">
      <span
        className="ui-mark ui-mark--agent"
        data-swatch={swatch}
        aria-hidden="true"
      >
        {mark}
        <span className={`ui-agent-dot ui-agent-dot--${state}`} />
      </span>
      <bdi>{name}</bdi>
      <span className="sr-only"> ({statusLabel})</span>
    </span>
  );
}

export function Card({
  identifier,
  title,
  priority,
  context,
  metadata,
  children,
  selected = false,
  gated = false,
  onSelect,
  detailId,
  className: extraClass,
}: {
  identifier: string;
  title: string;
  priority: ReactNode;
  context?: ReactNode;
  metadata?: ReactNode;
  children: ReactNode;
  selected?: boolean;
  gated?: boolean;
  onSelect?: () => void;
  detailId?: string;
  className?: string;
}) {
  const className = `ui-card${gated ? " ui-card--gate" : ""}${
    extraClass ? ` ${extraClass}` : ""
  }`;
  const content = (
    <>
      <span className="ui-card-kicker">
        <bdi dir="ltr" className="ui-id">
          {identifier}
        </bdi>
        {priority}
      </span>
      <span className="ui-card-title">{title}</span>
      {context && <span className="ui-card-context">{context}</span>}
      <span className="ui-card-footer">
        {metadata && <span className="ui-card-meta">{metadata}</span>}
        <span className="ui-card-owner">{children}</span>
      </span>
    </>
  );
  return onSelect ? (
    <button
      type="button"
      className={className}
      aria-pressed={selected}
      aria-controls={detailId}
      onClick={onSelect}
    >
      {content}
    </button>
  ) : (
    <div className={className}>{content}</div>
  );
}

export function Column({
  kind,
  title,
  count,
  children,
}: {
  kind: StatusKind;
  title: string;
  count: number;
  children: ReactNode;
}) {
  return (
    <section className="ui-column">
      <h3>
        <StatusIcon kind={kind} />
        <span>{title}</span>
        <span className="ui-id">{count}</span>
      </h3>
      {children}
    </section>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return (
    <kbd className="ui-kbd" dir="ltr">
      {children}
    </kbd>
  );
}

export function AppShell({
  sidebar,
  topBar,
  children,
}: {
  sidebar: ReactNode;
  topBar: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="ui-shell">
      {sidebar}
      <div className="ui-shell-content">
        {topBar}
        {children}
      </div>
    </div>
  );
}

export function Sidebar({ children }: { children: ReactNode }) {
  return <aside className="ui-sidebar">{children}</aside>;
}

export function TopBar({
  context,
  actions,
}: {
  context: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="ui-topbar">
      <div className="ui-topbar-context">{context}</div>
      {actions && <div className="ui-topbar-actions">{actions}</div>}
    </div>
  );
}

export function BlockingGate({
  label,
  question,
  children,
  action,
}: {
  label: string;
  question: string;
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="ui-gate">
      <p className="ui-gate-label">
        <StatusIcon kind="blocked" />
        {label}
      </p>
      <p className="ui-gate-question">{question}</p>
      <div className="ui-gate-owner">{children}</div>
      {action}
    </div>
  );
}

export function CodeBlock({
  label,
  commands,
  action,
}: {
  label: string;
  commands: readonly string[];
  action?: ReactNode;
}) {
  return (
    <div className="ui-code">
      <div className="ui-code-bar">
        <span>{label}</span>
        {action}
      </div>
      <pre dir="ltr">
        <code>
          {commands.map((command) => (
            <span key={command}>
              <span aria-hidden="true" className="ui-code-prompt">
                ${" "}
              </span>
              <bdi dir="ltr">{command}</bdi>
            </span>
          ))}
        </code>
      </pre>
    </div>
  );
}

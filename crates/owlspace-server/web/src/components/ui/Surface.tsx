import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Button } from "./Button";
import { StatusIcon } from "./StatusIcon";

export function Pill({
  children,
  tone = "neutral",
}: {
  children: ReactNode;
  tone?: "neutral" | "success" | "warning" | "danger";
}) {
  return <span className={`pill pill--${tone}`}>{children}</span>;
}
export function BlockingGate({
  owner,
  question,
  children,
}: {
  owner: string;
  question: string;
  children: ReactNode;
}) {
  return (
    <aside className="gate">
      <small className="gate-label">
        <StatusIcon kind="blocked" />
        Decision for {owner}
      </small>
      <p>{question}</p>
      {children}
    </aside>
  );
}
export function Kbd({ children }: { children: ReactNode }) {
  return <kbd>{children}</kbd>;
}
export function CodeBlock({
  code,
  prompt = false,
}: {
  code: string;
  prompt?: boolean;
}) {
  const [status, setStatus] = useState("");
  return (
    <div className="code-block">
      <pre>
        <code>
          {prompt && (
            <span className="prompt" aria-hidden="true">
              ${" "}
            </span>
          )}
          {code}
        </code>
      </pre>
      <Button
        variant="quiet"
        onClick={() =>
          void navigator.clipboard.writeText(code).then(
            () => setStatus("Copied"),
            () => setStatus("Copy failed"),
          )
        }
      >
        {status || "Copy"}
      </Button>
    </div>
  );
}
export function Dialog({
  open,
  close,
  title,
  children,
  dismissible = true,
  kind,
}: {
  open: boolean;
  close: () => void;
  title: string;
  children: ReactNode;
  dismissible?: boolean;
  kind?: "command-palette" | "navigation";
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    if (!open) return;
    const element = dialog.current;
    const focus = document.activeElement;
    element?.showModal();
    return () => {
      element?.close();
      if (focus instanceof HTMLElement && focus.isConnected) focus.focus();
    };
  }, [open]);
  if (!open) return null;
  return (
    <dialog
      ref={dialog}
      data-dialog-kind={kind}
      aria-labelledby={id}
      onCancel={(event) => {
        event.preventDefault();
        if (dismissible) close();
      }}
    >
      <header className="dialog-header row spread">
        <h2 id={id}>{title}</h2>
        <Button
          variant="quiet"
          aria-label="Close dialog"
          disabled={!dismissible}
          onClick={close}
        >
          ×
        </Button>
      </header>
      <div className="dialog-content">{children}</div>
    </dialog>
  );
}
export function EmptyState({
  title,
  detail,
  children,
}: {
  title: string;
  detail: string;
  children?: ReactNode;
}) {
  return (
    <section className="empty">
      <svg viewBox="0 0 56 40" fill="none" aria-hidden="true">
        <rect x="4" y="5" width="48" height="30" rx="4" stroke="currentColor" />
        <path
          d="M5 13h46M21 14v20m-10-15h5m10 0h10m-10 6h15"
          stroke="currentColor"
          strokeLinecap="round"
        />
        <circle cx="10" cy="9" r="1" fill="currentColor" />
      </svg>
      <h2>{title}</h2>
      <p>{detail}</p>
      {children}
    </section>
  );
}
export function Skeleton({ label = "Loading" }: { label?: string }) {
  return (
    <div role="status" className="skeleton">
      <span className="sr-only">{label}</span>
      <i />
      <i />
      <i />
    </div>
  );
}
export function Toast({ message }: { message: string }) {
  return (
    <div
      className={message ? "toast toast--visible" : "toast"}
      role="status"
      aria-live="polite"
    >
      {message}
    </div>
  );
}
export function ErrorState({
  error,
  again,
}: {
  error: unknown;
  again?: () => void;
}) {
  if (!error || (error instanceof DOMException && error.name === "AbortError"))
    return null;
  return (
    <div className="error" role="alert">
      {error instanceof Error ? error.message : "Something went wrong."}
      {again && (
        <Button variant="quiet" onClick={again}>
          Try again
        </Button>
      )}
    </div>
  );
}

import { bindSwipeDismiss } from "../../platform/swipe-dismiss";
import { useNavigationLock } from "./navigation-lock";
import { ValidationError } from "../../i18n/validation-error";
import { formatBytes } from "../../api/format";
import { ApiError, QuotaError } from "../../api/session";
import { useLocale } from "../../i18n/provider";
import type { StaticKey } from "../../i18n/translate";
import {
  useEffect,
  useEffectEvent,
  useId,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "./Button";
import { Icon, type IconName } from "./Icon";
import { copyText } from "./clipboard";
import type { LabelSwatch } from "../../lib/labelColor";
import { StatusIcon } from "./StatusIcon";

const pillSwatches = {
  success: "emerald",
  warning: "amber",
  danger: "crimson",
  info: "blue",
} satisfies Record<string, LabelSwatch>;

export function Pill({
  children,
  tone = "neutral",
}: {
  children: ReactNode;
  tone?: "neutral" | "accent" | keyof typeof pillSwatches;
}) {
  return (
    <span
      className={`pill pill--${tone}`}
      data-swatch={
        tone === "neutral" || tone === "accent" ? undefined : pillSwatches[tone]
      }
    >
      {children}
    </span>
  );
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
  const { t } = useLocale();
  return (
    <aside className="gate">
      <small className="gate-label">
        <StatusIcon kind="blocked" />
        {t("decision.for", { name: owner })}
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
  language,
  wrap = false,
}: {
  code: string;
  prompt?: boolean;
  language?: string;
  wrap?: boolean;
}) {
  const { t } = useLocale();
  const label = language ?? t("runtime.terminal");
  return (
    <div className={wrap ? "code-block code-block--wrap" : "code-block"}>
      <div className="code-block-header">
        <span>{label}</span>
        <CodeCopyButton key={code} code={code} />
      </div>
      <pre dir="ltr" tabIndex={0} aria-label={label}>
        <code>
          {prompt && (
            <span className="prompt" aria-hidden="true">
              ${" "}
            </span>
          )}
          {code}
        </code>
      </pre>
    </div>
  );
}

function CodeCopyButton({ code }: { code: string }) {
  const { t } = useLocale();
  const [status, setStatus] = useState<"common.copied" | "common.copyFailed">();
  return (
    <Button
      variant="quiet"
      onClick={async () => {
        setStatus(
          (await copyText(navigator, code))
            ? "common.copied"
            : "common.copyFailed",
        );
      }}
    >
      <span aria-live="polite">{t(status ?? "common.copy")}</span>
    </Button>
  );
}
export function Dialog({
  open,
  close,
  title,
  children,
  alert,
  footer,
  dismissible = true,
  dismissOnBackdrop = false,
  initialFocus,
  kind,
}: {
  open: boolean;
  close: () => void;
  title: string;
  children: ReactNode;
  alert?: ReactNode;
  footer?: ReactNode;
  dismissible?: boolean;
  dismissOnBackdrop?: boolean;
  initialFocus?: RefObject<HTMLElement | null>;
  kind?:
    | "command-palette"
    | "navigation"
    | "wide"
    | "connection-setup"
    | "machine-setup"
    | "agent-setup"
    | "compact"
    | "inspector"
    | "agent-inspector"
    | "card-properties"
    | "conversation-directory"
    | "file-details";
}) {
  const { t } = useLocale();
  useNavigationLock(open && !dismissible);
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  const closeDrawer = useEffectEvent(() => close());
  useEffect(() => {
    const element = dialog.current;
    if (open && dismissible && kind === "navigation" && element)
      return bindSwipeDismiss(element, closeDrawer);
  }, [open, dismissible, kind]);
  useEffect(() => {
    if (!open) return;
    const element = dialog.current;
    const focus = document.activeElement;
    element?.showModal();
    if (initialFocus?.current)
      initialFocus.current.focus({ preventScroll: true });
    else if (
      element?.contains(document.activeElement) &&
      document.activeElement?.matches(".dialog-header button")
    )
      element.focus();
    return () => {
      element?.close();
      if (focus instanceof HTMLElement && focus.isConnected) focus.focus();
    };
  }, [open, initialFocus]);
  if (!open) return null;
  return (
    <dialog
      ref={dialog}
      tabIndex={-1}
      data-dialog-kind={kind}
      aria-labelledby={id}
      onClick={(event) => {
        if (event.target !== event.currentTarget) return;
        event.stopPropagation();
        if (!dismissOnBackdrop || !dismissible) return;
        const rect = event.currentTarget.getBoundingClientRect();
        if (
          event.clientX < rect.left ||
          event.clientX > rect.right ||
          event.clientY < rect.top ||
          event.clientY > rect.bottom
        )
          close();
      }}
      onKeyDown={(event) => {
        if (
          event.key !== "Escape" ||
          event.defaultPrevented ||
          event.nativeEvent.isComposing
        )
          return;
        try {
          if (event.currentTarget.querySelector(":popover-open")) return;
        } catch {
          /* Minimal test DOM shims do not implement :popover-open. */
        }
        event.stopPropagation();
        event.preventDefault();
        if (dismissible) close();
      }}
      onCancel={(event) => {
        if (event.target !== event.currentTarget) return;
        event.stopPropagation();
        event.preventDefault();
        if (dismissible) close();
      }}
    >
      <header className="dialog-header row spread">
        <h2 id={id}>{title}</h2>
        <Button
          variant="quiet"
          aria-label={t("common.close")}
          disabled={!dismissible}
          onClick={close}
        >
          ×
        </Button>
      </header>
      <div className="dialog-content">{children}</div>
      {alert && <div className="dialog-alert">{alert}</div>}
      {footer && <footer className="dialog-footer">{footer}</footer>}
    </dialog>
  );
}
export function EmptyState({
  title,
  detail,
  variant = "page",
  icon,
  illustration,
  children,
}: {
  title: string;
  detail?: string;
  variant?: "page" | "section" | "filtered";
  icon?: IconName;
  illustration?: ReactNode;
  children?: ReactNode;
}) {
  const Heading = variant === "section" ? "h3" : "h2";
  return (
    <section className={`empty empty--${variant}`}>
      {variant === "page" &&
        (illustration ? (
          <span className="empty-illustration" aria-hidden="true">
            {illustration}
          </span>
        ) : icon ? (
          <span className="empty-icon" aria-hidden="true">
            <Icon name={icon} />
          </span>
        ) : null)}
      <Heading>{title}</Heading>
      {detail && <p>{detail}</p>}
      {children && <div className="empty-actions">{children}</div>}
    </section>
  );
}
export function Skeleton({ label }: { label?: string }) {
  const { t } = useLocale();
  return (
    <div role="status" className="skeleton">
      <span className="sr-only">{label ?? t("common.loading")}</span>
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
const requestErrors: Readonly<
  Partial<Record<number, Extract<StaticKey, `error.${string}`>>>
> = {
  400: "error.invalid",
  401: "error.auth",
  403: "error.forbidden",
  404: "error.unavailable",
  409: "error.conflict",
  422: "error.invalid",
  429: "error.rateLimit",
};

export function ErrorState({
  error,
  again,
  polite = false,
}: {
  error: unknown;
  again?: () => void;
  polite?: boolean;
}) {
  const { t, locale } = useLocale();
  if (!error || (error instanceof DOMException && error.name === "AbortError"))
    return null;
  const formatQuota = (value: number) =>
    error instanceof QuotaError && error.quota.metric.endsWith("bytes")
      ? formatBytes(value, locale)
      : new Intl.NumberFormat(locale).format(value);
  return (
    <div
      className="error"
      role={polite ? "status" : "alert"}
      aria-live={polite ? "polite" : undefined}
    >
      {error instanceof QuotaError
        ? error.quota.current == null
          ? t("error.quotaLimit", { limit: formatQuota(error.quota.limit) })
          : t("error.quotaUsage", {
              used: formatQuota(error.quota.current),
              limit: formatQuota(error.quota.limit),
            })
        : error instanceof ApiError
          ? t(requestErrors[error.status] ?? "error.request")
          : error instanceof ValidationError
            ? t(error.key)
            : error instanceof Error
              ? error.message
              : t("error.generic")}
      {again && (
        <Button variant="quiet" onClick={again}>
          {t("common.retry")}
        </Button>
      )}
    </div>
  );
}

import { bindSwipeDismiss } from "../../platform/swipe-dismiss";
import { useNavigationLock } from "./navigation-lock";
import { ValidationError } from "../../i18n/validation-error";
import { formatBytes } from "../../api/format";
import type { QueryKey } from "@tanstack/react-query";
import { organizationUsageKey } from "../../api/files";
import {
  ApiError,
  QuotaError,
  identityEpoch,
  queryClient,
  revalidateSession,
  useCapabilities,
  type Schema,
} from "../../api/session";
import {
  authorizedManagementPath,
  surfaceContextAction,
} from "../../shell/extension-surfaces";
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

export function isScheduleIntervalQuota(quota: Schema<"QuotaExceeded">) {
  return (
    quota.scope === "workspace" &&
    (quota.metric === "min_schedule_interval_seconds" ||
      quota.metric === "min_schedule_interval")
  );
}

export function isSeatQuota(error: unknown) {
  return (
    error instanceof QuotaError &&
    error.quota.scope === "organization" &&
    (error.quota.metric === "billable_seats" || error.quota.metric === "seats")
  );
}

export function scheduleIntervalLabel(seconds: number, locale: string) {
  const [value, unit] =
    seconds >= 3600 && seconds % 3600 === 0
      ? ([seconds / 3600, "hour"] as const)
      : seconds >= 60 && seconds % 60 === 0
        ? ([seconds / 60, "minute"] as const)
        : ([seconds, "second"] as const);
  return new Intl.NumberFormat(locale, {
    style: "unit",
    unit,
    unitDisplay: "long",
  }).format(value);
}

function quotaContext(error: QuotaError) {
  const { metric, scope } = error.quota;
  if (isScheduleIntervalQuota(error.quota)) return "schedule_interval";
  if (scope !== "organization") return;
  if (isSeatQuota(error)) return "seats";
  if (metric === "workspaces") return "workspaces";
  if (metric === "space_files_organization_bytes") return "storage";
  if (metric === "max_public_pages" || metric === "max_private_pages")
    return "pages_count";
  if (metric === "max_page_ttl_seconds") return "pages_ttl";
}

export function OrganizationLimitAction({
  org,
  context,
  preferredManageUrl,
  manageUrl,
  refreshKeys = [],
  explain = false,
}: {
  org: string;
  context: string;
  preferredManageUrl?: string | null | undefined;
  manageUrl?: string | null | undefined;
  refreshKeys?: readonly QueryKey[] | undefined;
  explain?: boolean;
}) {
  const { t } = useLocale();
  const surfaces = useCapabilities(true).data?.surfaces;
  const contextual = surfaceContextAction(surfaces, org, context);
  const href =
    authorizedManagementPath(surfaces, org, preferredManageUrl) ??
    contextual?.href ??
    authorizedManagementPath(surfaces, org, manageUrl);
  const cancel = useRef<() => void>(undefined);
  useEffect(() => () => cancel.current?.(), [org, href]);
  if (!href)
    return explain ? <span>{t("limits.askOrganizationAdmin")}</span> : null;

  function watchReturn() {
    cancel.current?.();
    const epoch = identityEpoch();
    const cleanup = () => {
      window.removeEventListener("focus", returned);
      document.removeEventListener("visibilitychange", returned);
      cancel.current = undefined;
    };
    const returned = () => {
      if (document.visibilityState !== "visible") return;
      cleanup();
      if (epoch !== identityEpoch()) return;
      void revalidateSession()
        .then((session) => {
          if (
            epoch !== identityEpoch() ||
            !session?.organizations.some((item) => item.organization_id === org)
          )
            return;
          return Promise.all(
            [organizationUsageKey(org), ...refreshKeys].map((queryKey) =>
              queryClient.invalidateQueries({ queryKey, exact: true }),
            ),
          );
        })
        .catch(() => {});
    };
    cancel.current = cleanup;
    window.addEventListener("focus", returned);
    document.addEventListener("visibilitychange", returned);
  }

  return (
    <a
      className="button button--secondary button--sm"
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      onClick={watchReturn}
      onAuxClick={(event) => {
        if (event.button === 1) watchReturn();
      }}
    >
      <bdi>
        {contextual?.label ??
          t(
            context === "pages_ttl"
              ? "pages.manageExpiryLimits"
              : context === "pages_count"
                ? "pages.managePageLimit"
                : "limits.managePlan",
          )}
      </bdi>
      <span className="sr-only">{t("limits.opensNewTab")}</span>
    </a>
  );
}

export function ErrorState({
  error,
  again,
  polite = false,
  quotaOrg,
  quotaRefreshKeys,
}: {
  error: unknown;
  again?: () => void;
  polite?: boolean;
  quotaOrg?: string | undefined;
  quotaRefreshKeys?: readonly QueryKey[] | undefined;
}) {
  const { t, locale } = useLocale();
  if (!error || (error instanceof DOMException && error.name === "AbortError"))
    return null;
  const formatQuota = (value: number) =>
    error instanceof QuotaError && error.quota.metric.endsWith("bytes")
      ? formatBytes(value, locale)
      : new Intl.NumberFormat(locale).format(value);
  const context = error instanceof QuotaError ? quotaContext(error) : undefined;
  return (
    <div
      className="error"
      role={polite ? "status" : "alert"}
      aria-live={polite ? "polite" : undefined}
    >
      {error instanceof QuotaError
        ? isScheduleIntervalQuota(error.quota)
          ? t("limits.minimumInterval", {
              interval: scheduleIntervalLabel(error.quota.limit, locale),
            })
          : error.quota.metric === "max_page_ttl_seconds" ||
              error.quota.current == null
            ? t("error.quotaLimit", {
                limit:
                  error.quota.metric === "max_page_ttl_seconds"
                    ? scheduleIntervalLabel(error.quota.limit, locale)
                    : formatQuota(error.quota.limit),
              })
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
      {quotaOrg && context && error instanceof QuotaError && (
        <div className="row">
          <OrganizationLimitAction
            org={quotaOrg}
            context={context}
            preferredManageUrl={error.quota.manage_url}
            refreshKeys={quotaRefreshKeys}
            explain
          />
        </div>
      )}
      {again && (
        <Button variant="quiet" onClick={again}>
          {t("common.retry")}
        </Button>
      )}
    </div>
  );
}

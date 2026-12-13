export type StatusKind =
  "backlog" | "ready" | "active" | "blocked" | "review" | "done" | "cancelled";

export function StatusIcon({
  kind,
  className = "ui-status-icon",
}: {
  kind: StatusKind;
  className?: string;
}) {
  switch (kind) {
    case "backlog":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-subtle`}
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="5.5"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeDasharray="2.2 2.2"
          />
        </svg>
      );
    case "ready":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-muted`}
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="5.5"
            stroke="currentColor"
            strokeWidth="1.5"
          />
        </svg>
      );
    case "active":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-neutral`}
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="5.5"
            stroke="currentColor"
            strokeWidth="1.5"
          />
          <path d="M8 2.5A5.5 5.5 0 0 1 13.5 8H8V2.5Z" fill="currentColor" />
        </svg>
      );
    case "blocked":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-warning`}
          aria-hidden="true"
        >
          <path
            d="M8 2.25 13 5.15v5.7L8 13.75 3 10.85v-5.7L8 2.25Z"
            stroke="currentColor"
            strokeWidth="1.4"
          />
          <path
            d="M6.6 6v4M9.4 6v4"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
          />
        </svg>
      );
    case "review":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-info`}
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="5.5"
            stroke="currentColor"
            strokeWidth="1.5"
          />
          <circle cx="8" cy="8" r="2.25" fill="currentColor" />
        </svg>
      );
    case "done":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-neutral`}
          aria-hidden="true"
        >
          <circle cx="8" cy="8" r="6" fill="currentColor" />
          <path
            d="m5.5 8.1 1.7 1.7 3.4-3.6"
            stroke="var(--owl-canvas)"
            strokeWidth="1.6"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "cancelled":
      return (
        <svg
          viewBox="0 0 16 16"
          fill="none"
          className={`${className} status-subtle`}
          aria-hidden="true"
        >
          <circle
            cx="8"
            cy="8"
            r="5.5"
            stroke="currentColor"
            strokeWidth="1.5"
          />
          <path
            d="m5.8 5.8 4.4 4.4m0-4.4-4.4 4.4"
            stroke="currentColor"
            strokeWidth="1.4"
            strokeLinecap="round"
          />
        </svg>
      );
  }
}

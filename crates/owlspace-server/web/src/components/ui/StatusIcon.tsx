export type StatusKind =
  "backlog" | "ready" | "active" | "blocked" | "review" | "done" | "cancelled";

const statuses = {
  backlog: <circle cx="8" cy="8" r="5.5" strokeDasharray="2.2 2.2" />,
  ready: <circle cx="8" cy="8" r="5.5" />,
  active: (
    <>
      <circle cx="8" cy="8" r="5.5" />
      <path d="M8 2.5a5.5 5.5 0 0 1 0 11Z" fill="currentColor" stroke="none" />
    </>
  ),
  blocked: (
    <>
      <path d="M6 2.25h4l3.75 3.75v4L10 13.75H6L2.25 10V6Z" />
      <path d="M6.6 6v4m2.8-4v4" strokeLinecap="round" />
    </>
  ),
  review: (
    <>
      <circle cx="8" cy="8" r="5.5" />
      <circle cx="8" cy="8" r="2.25" fill="currentColor" stroke="none" />
    </>
  ),
  done: (
    <>
      <circle cx="8" cy="8" r="6" fill="currentColor" stroke="none" />
      <path
        d="m5.5 8.1 1.7 1.7 3.4-3.6"
        stroke="var(--owl-surface)"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </>
  ),
  cancelled: (
    <path d="m4.25 4.25 7.5 7.5m0-7.5-7.5 7.5" strokeLinecap="round" />
  ),
};

const statusSwatches = {
  backlog: "slate",
  ready: undefined,
  active: "teal",
  blocked: "amber",
  review: "violet",
  done: "emerald",
  cancelled: undefined,
} as const;

export function StatusIcon({
  kind,
  className = "ui-status-icon",
}: {
  kind: StatusKind;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      data-swatch={statusSwatches[kind]}
      className={`${className} status-icon status-icon--${kind}`}
      aria-hidden="true"
    >
      {statuses[kind]}
    </svg>
  );
}

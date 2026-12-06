export type StatusKind =
  "backlog" | "ready" | "active" | "blocked" | "review" | "done" | "cancelled";

export function StatusIcon({
  kind,
  className = "h-3.5 w-3.5 shrink-0",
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
          className={`${className} text-owl-subtle`}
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
          className={`${className} text-owl-muted`}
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
          className={`${className} text-owl-accent`}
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
          className={`${className} text-owl-warning`}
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
          className={`${className} text-owl-info`}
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
          className={`${className} text-owl-success`}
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
          className={`${className} text-owl-subtle`}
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

export function GitHubIcon({ className = "h-4 w-4" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="currentColor"
      className={className}
      aria-hidden="true"
    >
      <path
        fillRule="evenodd"
        clipRule="evenodd"
        d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0 1 12 6.844a9.59 9.59 0 0 1 2.504.337c1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.02 10.02 0 0 0 22 12.017C22 6.484 17.522 2 12 2Z"
      />
    </svg>
  );
}

export function SunIcon({ className = "h-4 w-4" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      className={className}
      aria-hidden="true"
    >
      <circle cx="10" cy="10" r="3.5" stroke="currentColor" strokeWidth="1.5" />
      <path
        d="M10 2.5v2M10 15.5v2M2.5 10h2M15.5 10h2M4.7 4.7l1.4 1.4M13.9 13.9l1.4 1.4M15.3 4.7l-1.4 1.4M6.1 13.9l-1.4 1.4"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
      />
    </svg>
  );
}

export function MoonIcon({ className = "h-4 w-4" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      className={className}
      aria-hidden="true"
    >
      <path
        d="M15.7 12.5A6.2 6.2 0 0 1 7.5 4.3a6.5 6.5 0 1 0 8.2 8.2Z"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function GlobeIcon({
  className = "h-3.5 w-3.5",
}: {
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      className={className}
      aria-hidden="true"
    >
      <circle
        cx="10"
        cy="10"
        r="7.25"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <path
        d="M10 2.75c2.1 2 3.25 4.5 3.25 7.25S12.1 15.25 10 17.25M10 2.75C7.9 4.75 6.75 7.25 6.75 10S7.9 15.25 10 17.25M3.25 10h13.5"
        stroke="currentColor"
        strokeWidth="1.4"
      />
    </svg>
  );
}

export function CopyIcon({
  className = "h-3.5 w-3.5",
}: {
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      className={className}
      aria-hidden="true"
    >
      <rect
        x="7"
        y="7"
        width="9.5"
        height="9.5"
        rx="2"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <path
        d="M13 7V5.5A2 2 0 0 0 11 3.5H5.5a2 2 0 0 0-2 2V11a2 2 0 0 0 2 2H7"
        stroke="currentColor"
        strokeWidth="1.5"
      />
    </svg>
  );
}

export function CheckIcon({
  className = "h-3.5 w-3.5",
}: {
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      className={className}
      aria-hidden="true"
    >
      <path
        d="m4.5 10.5 3.5 3.5 7.5-8"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function RotateIcon({
  className = "h-3.5 w-3.5",
}: {
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      className={className}
      aria-hidden="true"
    >
      <path
        d="M4.5 10a5.5 5.5 0 1 0 1.4-3.7L4 8.2m0-4v4h4"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

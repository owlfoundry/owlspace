import type { ContextTab } from "../../api/agent-context-model";

export function ContextGuide({ tab }: { tab: ContextTab }) {
  return (
    <span className="context-guide empty-illustration" aria-hidden="true">
      <svg viewBox="0 0 144 92" aria-hidden="true">
        {tab === "instructions" ? (
          <>
            <rect
              className="guide-panel"
              x="21"
              y="12"
              width="86"
              height="68"
              rx="7"
            />
            <path d="M34 27h38M34 40h58M34 51h48" />
            <path className="guide-accent context-guide-ink" d="M34 62h34" />
            <path
              className="guide-accent"
              d="m79 67 3-12 29-29 9 9-29 29zm3-12 9 9m13-31 9 9"
            />
          </>
        ) : tab === "memory" ? (
          <>
            <rect x="23" y="10" width="80" height="60" rx="6" />
            <rect
              className="guide-panel"
              x="35"
              y="22"
              width="80"
              height="60"
              rx="6"
            />
            <path d="M48 38h25M48 51h47M48 63h36" />
            <path
              className="guide-accent context-guide-file"
              d="M86 20v21l8-6 8 6V20z"
            />
          </>
        ) : (
          <>
            <rect x="42" y="14" width="72" height="56" rx="6" />
            <rect
              className="guide-panel"
              x="28"
              y="24"
              width="72"
              height="56"
              rx="6"
            />
            <path d="M40 40h24M40 52h45M40 64h32" />
            <g className="guide-accent context-guide-file">
              <rect x="83" y="37" width="38" height="40" rx="6" />
              <path d="m89 50 13-6 13 6v14l-13 6-13-6zm0 0 13 6 13-6m-13 6v14" />
            </g>
          </>
        )}
      </svg>
    </span>
  );
}

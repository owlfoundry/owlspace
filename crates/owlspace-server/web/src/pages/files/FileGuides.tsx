import type { SpaceFileScope } from "../../api/space-files-model";

export function VersionsIllustration({ scope }: { scope: SpaceFileScope }) {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect x="23" y="10" width="48" height="60" rx="6" />
      <path d="M33 45h20m-20 8h12" />
      {scope === "personal" ? (
        <path d="M33 26h14v11H33zm3 0v-3a4 4 0 0 1 8 0v3m-4 5v1" />
      ) : scope === "organization" ? (
        <path d="M32 37h20m-18 0V19h11v18m0-12h5v12m-12-13h3m-3 5h3" />
      ) : (
        <path d="M33 20h18v16H33zm0 5h18m-12 0v11m6-11v11" />
      )}
      <g className="file-guide-version">
        <rect
          className="guide-panel"
          x="54"
          y="22"
          width="48"
          height="60"
          rx="6"
        />
        <path d="M64 36h12m-12 10h28m-28 8h21" />
        <g className="guide-accent">
          <rect x="84" y="54" width="36" height="26" rx="6" />
          <path d="M94 66a8 8 0 1 1 2 7m-2-12v6h6m2-4v5l3 2" />
        </g>
      </g>
    </svg>
  );
}

export function AttachmentIllustration() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect x="14" y="12" width="92" height="52" rx="9" />
      <path d="M26 64v10l13-10m-12-38h49m-49 8h30" />
      <rect
        className="guide-panel"
        x="26"
        y="42"
        width="46"
        height="14"
        rx="4"
      />
      <path d="M40 48l-3 3a2 2 0 0 1-3-3l2-2m10 3h18" />
      <g className="guide-accent file-guide-attachment">
        <rect x="86" y="34" width="42" height="48" rx="6" />
        <path d="M114 34v13h14m-32 9h22m-22 8h15m-15 8h8" />
      </g>
    </svg>
  );
}

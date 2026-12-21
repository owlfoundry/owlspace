import "../styles/surfaces/settings-guides.css";

export function AutomationGuide({ schedule }: { schedule: boolean }) {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      {schedule ? (
        <>
          <circle className="guide-panel" cx="32" cy="46" r="23" />
          <path d="M32 27v2m17 17h2M32 63v2M13 46h2" />
          <path className="settings-ink settings-clock" d="M32 33v13l9 5" />
        </>
      ) : (
        <>
          <rect x="6" y="20" width="44" height="32" rx="6" />
          <path d="M14 29h20" />
          <g className="settings-card-move">
            <rect
              className="guide-panel"
              x="15"
              y="36"
              width="44"
              height="34"
              rx="6"
            />
            <circle className="guide-accent" cx="25" cy="47" r="4" />
            <path d="M34 47h16M23 58h19" />
          </g>
        </>
      )}
      <path className="settings-send" d="M67 46h18m-5-5 5 5-5 5" />
      <g className="guide-accent settings-receive">
        <rect x="94" y="25" width="42" height="42" rx="9" />
        <path d="M104 41h22v14h-22zm11 0v-5m-3 0h6m-17 10v4m28-4v4m-19-3v2m10-2v2" />
      </g>
    </svg>
  );
}

export function ConnectorGuide() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect
        className="guide-panel"
        x="58"
        y="13"
        width="72"
        height="66"
        rx="8"
      />
      <path d="M59 29h70M68 21h1m5 0h1m5 0h1" />
      <g className="settings-receive">
        <path d="M93 42h25M93 54h17M93 66h21" />
        <path
          className="settings-ink"
          d="m79 42 2 2 4-5m-6 15 2 2 4-5m-6 15 2 2 4-5"
        />
      </g>
      <g className="guide-accent settings-plug">
        <path d="M11 67h8a8 8 0 0 0 8-8v-3a5 5 0 0 1 5-5h4m16-5h10m-10 10h10" />
        <rect x="36" y="40" width="17" height="22" rx="5" />
      </g>
    </svg>
  );
}

export function WebhookGuide() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect x="8" y="17" width="44" height="24" rx="5" />
      <path d="M17 29h5m7 0h13" />
      <g className="guide-accent settings-card-move">
        <rect x="8" y="51" width="44" height="24" rx="5" />
        <path d="m16 63 3 3 5-6m6 3h12" />
      </g>
      <path
        className="settings-send"
        d="M58 63h6q7 0 7-7v-3q0-7 7-7h7m-5-5 5 5-5 5"
      />
      <rect
        className="guide-panel"
        x="93"
        y="22"
        width="44"
        height="48"
        rx="7"
      />
      <path d="M94 34h42m-35-6h1m5 0h1" />
      <path
        className="settings-ink settings-receive"
        d="m108 46-6 6 6 6m14-12 6 6-6 6m-5-14-4 16"
      />
    </svg>
  );
}

export function CredentialGuide() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect
        className="guide-panel"
        x="20"
        y="12"
        width="82"
        height="66"
        rx="8"
      />
      <path d="M32 24h10v10H32zm0 16h10v10H32zm0 16h10v10H32zm18-27h37M50 45h24M50 61h18" />
      <path
        className="settings-ink settings-select-scope"
        d="m34 29 2 2 4-5m-6 19 2 2 4-5"
      />
      <g className="guide-accent settings-receive">
        <rect x="82" y="44" width="40" height="32" rx="6" />
        <path d="M91 44v-7a11 11 0 0 1 22 0v7m-11 17v4" />
        <circle cx="102" cy="58" r="3" />
      </g>
    </svg>
  );
}

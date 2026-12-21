function MessageBubble() {
  return (
    <g className="guide-accent discussion-bubble">
      <path
        className="guide-accent"
        d="M84 24h40a8 8 0 0 1 8 8v19a8 8 0 0 1-8 8H96l-12 9v-9a8 8 0 0 1-8-8V32a8 8 0 0 1 8-8Z"
      />
      <path d="M88 37h32m-32 9h20" />
    </g>
  );
}

export function ChannelGuide() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect x="12" y="10" width="96" height="72" rx="8" />
      <path d="M13 32h62M26 15l-2 12m8-12-2 12m-9-8h14m-15 5h14" />
      <path className="discussion-topic" d="M43 21h26" />
      <rect
        className="guide-panel"
        x="20"
        y="54"
        width="54"
        height="20"
        rx="6"
      />
      <path d="M29 64h17m13 0h7m-4-4 4 4-4 4" />
      <MessageBubble />
    </svg>
  );
}

export function DirectGuide() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect x="16" y="8" width="82" height="76" rx="8" />
      <circle cx="34" cy="24" r="5" />
      <path d="M46 24h19M46 68h29" />
      <circle cx="34" cy="68" r="5" />
      <g className="discussion-contact">
        <rect
          className="guide-panel"
          x="10"
          y="34"
          width="74"
          height="24"
          rx="6"
        />
        <circle cx="25" cy="44" r="3.5" />
        <path d="M18 52c1-6 13-6 14 0M39 46h15m7 0 3 3 6-7" />
      </g>
      <MessageBubble />
    </svg>
  );
}

export function MessageGuide() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <path
        className="guide-panel"
        d="M36 16h47a9 9 0 0 1 9 9v20a9 9 0 0 1-9 9H57L44 64V54h-8a9 9 0 0 1-9-9V25a9 9 0 0 1 9-9Z"
      />
      <path d="M40 30h38M40 40h14" />
      <g className="guide-accent discussion-bubble">
        <path
          className="guide-accent"
          d="M73 39h37a8 8 0 0 1 8 8v14a8 8 0 0 1-8 8h-4v9l-12-9H73a8 8 0 0 1-8-8V47a8 8 0 0 1 8-8Z"
        />
        <path d="M78 54h27" />
      </g>
    </svg>
  );
}

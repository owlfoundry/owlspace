import { useLocale } from "../../i18n/provider";

export function BoardSteps() {
  const { t } = useLocale();
  return (
    <ol className="empty-steps">
      <li>
        <svg viewBox="0 0 144 92" aria-hidden="true">
          <rect x="14" y="10" width="116" height="72" rx="8" />
          <path d="M26 23h27" />
          <rect
            className="guide-panel"
            x="26"
            y="32"
            width="92"
            height="20"
            rx="4"
          />
          <path className="board-guide-name" d="M35 42h40" />
          <rect
            className="guide-accent"
            x="82"
            y="60"
            width="36"
            height="13"
            rx="4"
          />
          <path className="guide-accent" d="M93 66.5h14" />
        </svg>
        <strong>{t("boardList.nameStep")}</strong>
        <p>{t("boardList.nameHint")}</p>
      </li>
      <li>
        <svg viewBox="0 0 144 92" aria-hidden="true">
          <rect x="10" y="10" width="124" height="72" rx="8" />
          <path d="M11 28h122M20 19h40M53 36v38m38-38v38M20 39h18m23 0h16m22 0h18" />
          <g className="guide-accent board-guide-card">
            <rect x="17" y="48" width="29" height="24" rx="4" />
            <path d="M23 56h16m-16 7h10" />
          </g>
        </svg>
        <strong>{t("boardList.cardStep")}</strong>
        <p>{t("boardList.cardHint")}</p>
      </li>
    </ol>
  );
}

export function CardsIllustration() {
  return (
    <svg viewBox="0 0 144 92" aria-hidden="true">
      <rect x="9" y="8" width="52" height="34" rx="5" />
      <rect x="83" y="8" width="52" height="34" rx="5" />
      <path d="M10 18h50M27 23v13m16-13v13M84 18h50M101 23v13m16-13v13" />
      <rect
        className="guide-panel"
        x="14"
        y="23"
        width="9"
        height="10"
        rx="2"
      />
      <rect
        className="guide-panel"
        x="105"
        y="23"
        width="9"
        height="10"
        rx="2"
      />
      <path d="M35 42v5q0 6 6 6h10m58-11v5q0 6-6 6H93" />
      <g className="guide-accent board-guide-row">
        <rect x="42" y="48" width="60" height="15" rx="4" />
        <path d="M50 55.5h1m7 0h31" />
      </g>
      <g className="guide-accent board-guide-row">
        <rect x="42" y="68" width="60" height="15" rx="4" />
        <path d="M50 75.5h1m7 0h22" />
      </g>
    </svg>
  );
}

import { useLocale } from "../../i18n/provider";

export function AgentBadge() {
  return (
    <g className="guide-accent step-agent">
      <rect x="88" y="40" width="44" height="44" rx="10" />
      <path d="M99 57h22v14H99zm11 0v-5m-3 0h6m-17 10v4m28-4v4m-19-3v2m10-2v2" />
    </g>
  );
}

export function LocalMachineSteps() {
  const { t } = useLocale();
  return (
    <ol className="empty-steps">
      <li>
        <svg viewBox="0 0 144 92" aria-hidden="true">
          <path d="M52 66v11m16-11v11m-27 0h38" />
          <rect x="12" y="10" width="96" height="56" rx="7" />
          <path d="M13 53h94M23 24h22m-22 8h43m-43 8h29" />
          <rect
            className="guide-panel"
            x="60"
            y="39"
            width="72"
            height="32"
            rx="8"
          />
          <path d="M70 50h10v10H70zm0 4h10m-6 0v6" />
          <rect
            className="step-switch"
            x="92"
            y="47"
            width="30"
            height="16"
            rx="8"
          />
          <circle className="step-knob" cx="114" cy="55" r="5.5" />
        </svg>
        <strong>{t("runtime.attachLocalStep")}</strong>
        <p>{t("runtime.attachLocalHint")}</p>
      </li>
      <li>
        <svg viewBox="0 0 144 92" aria-hidden="true">
          <rect x="14" y="10" width="104" height="64" rx="8" />
          <path d="M15 26h102M24 18h1m5 0h1m5 0h1" />
          <path className="step-command" d="m27 38 5 5-5 5m13-5h36m-49 14h23" />
          <AgentBadge />
        </svg>
        <strong>{t("runtime.addAgent")}</strong>
        <p>{t("runtime.addLocalAgentHint")}</p>
      </li>
    </ol>
  );
}

import { useLocale } from "../i18n/provider";

export function AgentLabel() {
  const { t } = useLocale();
  return <span className="agent-label">{t("identity.agentLabel")}</span>;
}

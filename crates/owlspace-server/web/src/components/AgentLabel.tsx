import { useLocale } from "../i18n/provider";
import { Icon } from "./ui/Icon";

export function AgentLabel() {
  const { t } = useLocale();
  const label = t("identity.agentLabel");
  return (
    <span className="agent-label" role="img" aria-label={label} title={label}>
      <Icon name="bot" />
    </span>
  );
}

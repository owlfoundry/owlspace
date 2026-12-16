import type { People } from "../api/boards";
import type { Schema } from "../api/session";
import { codeLabel } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { Pill } from "./ui";

export function MentionDeliveries({
  deliveries,
  agents,
}: {
  deliveries: Schema<"MentionDelivery">[] | undefined;
  agents: People["agents"];
}) {
  const { t } = useLocale();
  if (!deliveries?.length) return null;
  return (
    <div className="row collab-wrap">
      {deliveries.map(({ agent_id, status, reason }) => (
        <Pill key={agent_id}>
          {agents.find((agent) => agent.agent_id === agent_id)?.name ??
            t("discussions.agent")}
          {" · "}
          {codeLabel(t, status)}
          {reason && ` · ${codeLabel(t, reason)}`}
        </Pill>
      ))}
    </div>
  );
}

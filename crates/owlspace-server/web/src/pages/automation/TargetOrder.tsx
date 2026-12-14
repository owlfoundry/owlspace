import { useLocale } from "../../i18n/provider";
import {
  AgentBadge,
  Icon,
  Button,
  Field,
  Combobox,
  Option,
} from "../../components/ui";
import { type Agent, agentLabel } from "./model";

export function TargetOrder({
  agents,
  ids,
  set,
  disabled,
}: {
  agents: Agent[];
  ids: string[];
  set: (_ids: string[]) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  const remaining = agents.filter(
    (agent) =>
      agent.credential_active &&
      agent.delivery_purposes.includes("automation") &&
      !ids.includes(agent.agent_id),
  );
  function move(index: number, amount: number) {
    const next = [...ids];
    const id = next[index];
    const swap = next[index + amount];
    if (!id || !swap) return;
    next[index] = swap;
    next[index + amount] = id;
    set(next);
  }
  return (
    <fieldset className="collab-fieldset" disabled={disabled}>
      <legend>{t("targetOrder.agentPriority")}</legend>
      <p className="meta">
        {t("targetOrder.owlspaceSelectsTheFirstEligibleAgentAt")}
      </p>
      <ol className="collab-list">
        {ids.map((id, index) => (
          <li className="collab-item" key={id}>
            <div className="row spread collab-wrap">
              <span className="row">
                <bdi className="meta">{index + 1}.</bdi>
                <AgentBadge
                  name={agentLabel(agents, id)}
                  status={
                    agents.find((agent) => agent.agent_id === id)?.presence ??
                    "unknown"
                  }
                />
                {agentLabel(agents, id)}
              </span>
              <div className="row collab-wrap">
                <Button
                  variant="quiet"
                  disabled={!index}
                  aria-label={t("automation.targetUp", {
                    name: agentLabel(agents, id),
                  })}
                  onClick={() => move(index, -1)}
                >
                  <Icon name="up" />
                </Button>
                <Button
                  variant="quiet"
                  disabled={index === ids.length - 1}
                  aria-label={t("automation.targetDown", {
                    name: agentLabel(agents, id),
                  })}
                  onClick={() => move(index, 1)}
                >
                  <Icon name="down" />
                </Button>
                <Button
                  variant="quiet-danger"
                  onClick={() => set(ids.filter((entry) => entry !== id))}
                >
                  {t("common.remove")}
                </Button>
              </div>
            </div>
          </li>
        ))}
      </ol>
      {remaining.length > 0 && (
        <Field label={t("targetOrder.addTargetAgent")}>
          <Combobox
            value=""
            disabled={disabled}
            onValueChange={(nextValue) => {
              if (nextValue) set([...ids, nextValue]);
            }}
          >
            <Option value="">{t("targetOrder.selectAnAgent")}</Option>
            {remaining.map((agent) => (
              <Option
                key={agent.agent_id}
                value={agent.agent_id}
                icon={<AgentBadge name={agent.name} status={agent.presence} />}
              >
                {agent.name}
              </Option>
            ))}
          </Combobox>
        </Field>
      )}
      {!ids.length && !remaining.length && (
        <p className="muted">
          {t("targetOrder.noAgentsWithTheAutomationDeliveryPurpose")}
        </p>
      )}
    </fieldset>
  );
}

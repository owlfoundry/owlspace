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
      <legend>Target Agents · fallback order</legend>
      <p className="meta">
        OwlSpace selects the first eligible Agent at firing time.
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
                  aria-label={`Move ${agentLabel(agents, id)} up`}
                  onClick={() => move(index, -1)}
                >
                  <Icon name="up" />
                </Button>
                <Button
                  variant="quiet"
                  disabled={index === ids.length - 1}
                  aria-label={`Move ${agentLabel(agents, id)} down`}
                  onClick={() => move(index, 1)}
                >
                  <Icon name="down" />
                </Button>
                <Button
                  variant="quiet-danger"
                  onClick={() => set(ids.filter((entry) => entry !== id))}
                >
                  Remove
                </Button>
              </div>
            </div>
          </li>
        ))}
      </ol>
      {remaining.length > 0 && (
        <Field label="Add target Agent">
          <Combobox
            value=""
            disabled={disabled}
            onValueChange={(nextValue) => {
              if (nextValue) set([...ids, nextValue]);
            }}
          >
            <Option value="">Select an Agent</Option>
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
          No Agents with the automation delivery purpose are visible.
        </p>
      )}
    </fieldset>
  );
}

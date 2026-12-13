import { canMove, type Card, type Column, type People } from "../../api/boards";
import { titleCase } from "../../api/workspace";
import { AgentBadge, Select } from "../../components/ui/Primitives";

export const cardText = (card: Card) => `#${card.card_number}`;
export function CardNumber({ card }: { card: Card }) {
  return (
    <bdi dir="ltr" className="card-number">
      {cardText(card)}
    </bdi>
  );
}
export function Execution({
  card,
  people,
  full = false,
}: {
  card: Card;
  people: People;
  full?: boolean;
}) {
  const agent = people.agents.find(
    (entry) => entry.agent_id === card.execution_agent_id,
  );
  const observation = card.task_status;
  if (!card.execution_agent_id && !observation) return null;
  return (
    <div className="card-execution">
      {card.execution_agent_id && (
        <>
          <AgentBadge
            name={agent?.name ?? "Agent"}
            status={agent?.presence ?? "unknown"}
          />
          <span>
            {agent?.name ?? "Execution Agent"}
            {full && ` · ${titleCase(agent?.presence ?? "unknown")}`}
          </span>
        </>
      )}
      {observation && (
        <span
          className="meta-pill"
          title={
            observation.observed_at
              ? `Observed ${new Date(observation.observed_at).toLocaleString()}`
              : undefined
          }
        >
          Task · {titleCase(observation.status)}
        </span>
      )}
      {full && observation && (
        <small className="muted">
          Delivery <bdi dir="ltr">{observation.delivery_id}</bdi>
          {observation.observed_at &&
            ` · ${new Date(observation.observed_at).toLocaleString()}`}
        </small>
      )}
    </div>
  );
}
export function MoveSelect({
  card,
  columns,
  move,
  disabled,
}: {
  card: Card;
  columns: Column[];
  move: (_to: Column) => void;
  disabled?: boolean;
}) {
  const available = columns.filter((column) => canMove(card, column));
  if (!available.length) return null;
  return (
    <Select
      className="card-move"
      value=""
      disabled={disabled}
      aria-label={`Move ${cardText(card)}`}
      onChange={(event) => {
        const to = available.find(({ id }) => id === event.currentTarget.value);
        if (to) move(to);
      }}
    >
      <option value="">Move…</option>
      {available.map((column) => (
        <option key={column.id} value={column.id}>
          {column.name}
        </option>
      ))}
    </Select>
  );
}

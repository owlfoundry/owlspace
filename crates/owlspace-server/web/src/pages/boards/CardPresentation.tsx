import { Tooltip } from "../../components/ui/Tooltip";
import { codeLabel } from "../../i18n/labels";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { canMove, type Card, type Column, type People } from "../../api/boards";
import { AgentBadge, Select, Option, StatusIcon } from "../../components/ui";

export function PriorityIcon({ value }: { value: Card["priority"] }) {
  return (
    <svg
      viewBox="0 0 16 16"
      className="ui-icon priority-icon"
      data-priority={value}
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
    >
      {value === "none" ? (
        <path d="M3 8h10" />
      ) : value === "urgent" ? (
        <path d="M8 3v6m0 3h.1" />
      ) : (
        <path
          d={
            value === "low"
              ? "M3 12v-3"
              : value === "medium"
                ? "M3 12v-3m5 3V6"
                : "M3 12v-3m5 3V6m5 6V3"
          }
        />
      )}
    </svg>
  );
}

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
  const { locale, t } = useLocale();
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
            {agent?.name ?? t("card.executionAgent")}
            {full && ` · ${codeLabel(t, agent?.presence ?? "unknown")}`}
          </span>
        </>
      )}
      {observation && (
        <Tooltip
          text={
            observation.observed_at
              ? t("card.observedAt", {
                  time: formatDate(locale, observation.observed_at),
                })
              : undefined
          }
          describe
        >
          <span className="meta-pill" tabIndex={0}>
            {t("cardPresentation.task")} {codeLabel(t, observation.status)}
          </span>
        </Tooltip>
      )}
      {full && observation && (
        <small className="muted">
          {t("cardPresentation.delivery")}{" "}
          <bdi dir="ltr">{observation.delivery_id}</bdi>
          {observation.observed_at &&
            ` · ${formatDate(locale, observation.observed_at)}`}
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
  const { t } = useLocale();
  const available = columns.filter((column) => canMove(card, column));
  if (!available.length) return null;
  return (
    <Select
      className="card-move"
      value=""
      disabled={disabled}
      aria-label={t("card.moveNamed", { name: cardText(card) })}
      onValueChange={(nextValue) => {
        const to = available.find(({ id }) => id === nextValue);
        if (to) move(to);
      }}
    >
      <Option value="">{t("board.move")}</Option>
      {available.map((column) => (
        <Option
          key={column.id}
          value={column.id}
          icon={<StatusIcon kind={column.category} />}
        >
          {column.name}
        </Option>
      ))}
    </Select>
  );
}

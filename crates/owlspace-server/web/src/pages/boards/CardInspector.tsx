import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import { Link, useLocation } from "react-router";
import {
  checkRevision,
  moveCard,
  patchCard,
  type Board,
  type Card,
  type CardSnapshot,
  type Column,
  type People,
} from "../../api/boards";
import {
  api,
  appUrl,
  ensureOk,
  required,
  type Schema,
} from "../../api/session";
import {
  cardApi,
  priorities,
  readable,
  titleCase,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import { GuardPaused } from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  ErrorState,
  Field,
  Select,
  Textarea,
} from "../../components/ui/Primitives";
import { StatusIcon } from "../../components/ui/StatusIcon";
import { field, useAction } from "../../components/ui/action";
import { CardNumber, Execution, MoveSelect } from "./CardPresentation";
import {
  CardAttachments,
  CardDiscussion,
  RevisionEditor,
  SafeMarkdown,
  useCardComments,
} from "./CardNotes";

type Model = {
  scope: Scope;
  account: string;
  board: Board;
  columns: Column[];
  card: CardSnapshot;
  cards: Card[];
  labels: Schema<"Label">[];
  milestones: Schema<"Milestone">[];
  people: People;
  writable: boolean;
  canManage: boolean;
  back: () => void;
  refresh: () => Promise<unknown>;
  cardLink: (_id: string) => string;
  openCard: (_id: string) => void;
};
function reference(card: Card) {
  return `#${card.card_number} ${card.title}`;
}
const satisfied = (card: CardSnapshot, cards: Card[]) =>
  card.prerequisite_ids.every((id) =>
    cards.some(
      (item) =>
        item.id === id &&
        (item.category === "done" || item.category === "cancelled"),
    ),
  );
function Gate({
  card,
  cards,
  writable,
  columns,
  people,
  scope,
  refresh,
}: Model) {
  const [opening, setOpening] = useState(false);
  const action = useAction();
  const path = { ...scope, card: card.id };
  const gate = card.blocking_gate;
  const ref = useRef<HTMLElement>(null);
  const { hash } = useLocation();
  const owners = people.members.filter(({ principal_id }) =>
    card.assignee_principal_ids.includes(principal_id),
  );
  useLayoutEffect(() => {
    if (hash === "#blocking-gate" && gate) ref.current?.focus();
  }, [hash, gate]);
  const perform = (operation: () => Promise<void>) =>
    action.run(async () => {
      try {
        await operation();
      } finally {
        await refresh();
      }
    });
  if (!gate) {
    if (
      !writable ||
      !["ready", "active", "review"].includes(card.category) ||
      !columns.some(
        (column) =>
          column.category === "blocked" && column.is_default_for_category,
      )
    )
      return null;
    return (
      <div className="gate-open">
        <Button
          variant="quiet"
          aria-expanded={opening}
          onClick={() => setOpening(!opening)}
        >
          {opening ? "Cancel gate" : "Open Blocking Gate"}
        </Button>
        {opening && (
          <form
            className="product-form"
            onSubmit={(event) => {
              event.preventDefault();
              const reason = field(new FormData(event.currentTarget), "reason");
              void perform(async () => {
                checkRevision(
                  await api.POST(`${cardApi}/blocking-gates`, {
                    params: { path },
                    body: { expected_revision: card.revision, reason },
                  }),
                );
                setOpening(false);
              });
            }}
          >
            <Field label="Decision question">
              <Textarea
                name="reason"
                required
                rows={3}
                placeholder="What needs a decision?"
              />
            </Field>
            <Button type="submit" disabled={action.pending}>
              Open gate
            </Button>
            <ErrorState error={action.error} />
          </form>
        )}
      </div>
    );
  }
  const legal = (["ready", "backlog", "cancelled"] as const).filter(
    (category) =>
      (category !== "ready" || satisfied(card, cards)) &&
      columns.some(
        (column) =>
          column.category === category && column.is_default_for_category,
      ),
  );
  return (
    <section
      ref={ref}
      tabIndex={-1}
      id="blocking-gate"
      className="inspector-gate"
      aria-label="Open Blocking Gate"
    >
      <div className="gate-heading">
        <StatusIcon kind="blocked" />
        <strong>Decision needed</strong>
      </div>
      <small>
        {owners.length
          ? `Decision for ${owners.map(({ display_name }) => display_name).join(", ")}`
          : "Decision for a Workspace colleague"}
      </small>
      <p>{gate.reason}</p>
      {writable && (
        <form
          className="product-form"
          onSubmit={(event) => {
            event.preventDefault();
            const form = new FormData(event.currentTarget);
            const destination = legal.find(
              (item) => item === field(form, "destination"),
            );
            if (!destination) return;
            void perform(async () =>
              checkRevision(
                await api.POST(`${cardApi}/blocking-gates/{gate}/resolve`, {
                  params: { path: { ...path, gate: gate.id } },
                  body: {
                    destination,
                    expected_revision: card.revision,
                    note: field(form, "note") || null,
                  },
                }),
              ),
            );
          }}
        >
          <Field label="Resolve into">
            <Select name="destination" defaultValue={legal[0]}>
              {legal.map((category) => (
                <option key={category} value={category}>
                  {titleCase(category)}
                </option>
              ))}
            </Select>
          </Field>
          {!satisfied(card, cards) && (
            <small>
              Ready becomes available when prerequisites are complete.
            </small>
          )}
          <Field label="Resolution note">
            <Textarea name="note" rows={2} />
          </Field>
          <Button
            className="decision-button"
            type="submit"
            disabled={!legal.length || action.pending}
          >
            Resolve gate
          </Button>
        </form>
      )}
      <ErrorState error={action.error} />
    </section>
  );
}

function Properties({
  scope,
  board,
  columns,
  card,
  cards,
  labels,
  milestones,
  people,
  writable,
  canManage,
  refresh,
  cardLink,
  openCard,
}: Model) {
  const action = useAction();
  const path = { ...scope, card: card.id };
  const patch = (changes: Schema<"CardPatch">) =>
    action.run(async () => {
      try {
        await patchCard(scope, card, changes);
      } finally {
        await refresh();
      }
    });
  const toggleLabel = (id: string) =>
    void patch({
      label_ids: card.label_ids.includes(id)
        ? card.label_ids.filter((label) => label !== id)
        : [...card.label_ids, id],
    });
  const children = cards.filter(
    (child) => child.parent_card_id === card.id && !child.archived_at,
  );
  const parent = cards.find(({ id }) => id === card.parent_card_id);
  const assigned = people.members.filter(({ principal_id }) =>
    card.assignee_principal_ids.includes(principal_id),
  );
  const tags = labels.filter(({ id }) => card.label_ids.includes(id));
  const milestone = milestones.find(({ id }) => id === card.milestone_id);
  function assign(
    principal_ids: string[],
    execution: Schema<"ExecutionSelection">,
  ) {
    void action.run(async () => {
      try {
        checkRevision(
          await api.PUT(`${cardApi}/assignees`, {
            params: { path },
            body: {
              expected_revision: card.revision,
              principal_ids,
              execution,
            },
          }),
        );
      } finally {
        await refresh();
      }
    });
  }
  function open(event: React.MouseEvent, id: string) {
    if (
      event.metaKey ||
      event.ctrlKey ||
      event.altKey ||
      event.shiftKey ||
      event.button !== 0
    )
      return;
    event.preventDefault();
    openCard(id);
  }
  return (
    <section className="inspector-section">
      <h3>Properties</h3>
      <div className="inspector-property">
        <span>Column</span>
        <span>
          {columns.find(({ id }) => id === card.column_id)?.name ??
            titleCase(card.category)}
        </span>
      </div>
      {writable && !card.blocking_gate && (
        <MoveSelect
          card={card}
          columns={columns}
          disabled={action.pending}
          move={(to) =>
            void action.run(async () => {
              try {
                await moveCard(
                  scope,
                  board,
                  columns,
                  cards.filter(
                    (entry) =>
                      entry.board_id === board.id && !entry.archived_at,
                  ),
                  card,
                  to,
                );
              } finally {
                await refresh();
              }
            })
          }
        />
      )}
      {writable ? (
        <Field label="Priority">
          <Select
            value={card.priority}
            disabled={action.pending}
            onChange={(event) => {
              const priority = priorities.find(
                (item) => item === event.currentTarget.value,
              );
              if (priority) void patch({ priority });
            }}
          >
            {priorities.map((priority) => (
              <option key={priority} value={priority}>
                {titleCase(priority)}
              </option>
            ))}
          </Select>
        </Field>
      ) : (
        <div className="inspector-property">
          <span>Priority</span>
          <span>{titleCase(card.priority)}</span>
        </div>
      )}
      <div className="inspector-property">
        <span>Assignees</span>
        <span>
          {assigned.map(({ display_name }) => display_name).join(", ") ||
            (card.assignee_principal_ids.length > 0
              ? "No visible human assignees"
              : "Unassigned")}
        </span>
      </div>
      {writable && !!people.members.length && (
        <details className="product-settings">
          <summary>Manage human assignees</summary>
          <div className="product-checklist">
            {people.members.map((person) => (
              <label className="product-check" key={person.principal_id}>
                <input
                  type="checkbox"
                  checked={card.assignee_principal_ids.includes(
                    person.principal_id,
                  )}
                  disabled={action.pending}
                  onChange={(event) => {
                    const principals = event.currentTarget.checked
                      ? [...card.assignee_principal_ids, person.principal_id]
                      : card.assignee_principal_ids.filter(
                          (id) => id !== person.principal_id,
                        );
                    assign(principals, { kind: "keep" });
                  }}
                />{" "}
                {person.display_name}
              </label>
            ))}
          </div>
        </details>
      )}
      <Execution full card={card} people={people} />
      {writable && (
        <Field label="Execution Agent">
          <Select
            value={card.execution_agent_id ?? ""}
            disabled={action.pending}
            onChange={(event) => {
              const agent = event.currentTarget.value;
              if (!agent)
                assign(card.assignee_principal_ids, { kind: "clear" });
              else
                assign([...new Set([...card.assignee_principal_ids, agent])], {
                  kind: "select",
                  agent_id: agent,
                });
            }}
          >
            <option value="">No execution Agent</option>
            {card.execution_agent_id &&
              !people.agents.some(
                ({ agent_id }) => agent_id === card.execution_agent_id,
              ) && (
                <option value={card.execution_agent_id} disabled>
                  Current Agent · Unknown
                </option>
              )}
            {people.agents.map((agent) => (
              <option
                key={agent.agent_id}
                value={agent.agent_id}
                disabled={!agent.credential_active || !agent.owner_can_write}
              >
                {agent.name} · {titleCase(agent.presence)}
              </option>
            ))}
          </Select>
        </Field>
      )}
      <div className="inspector-property">
        <span>Labels</span>
        <span>
          {tags.length
            ? tags.map((tag) => (
                <span className="meta-pill" key={tag.id}>
                  {tag.name}
                  {tag.archived_at && " · Archived"}
                </span>
              ))
            : "None"}
        </span>
      </div>
      {writable &&
        labels.some(
          (label) => !label.archived_at || card.label_ids.includes(label.id),
        ) && (
          <details className="product-settings">
            <summary>Manage labels</summary>
            <div className="product-checklist">
              {labels
                .filter(
                  (label) =>
                    !label.archived_at || card.label_ids.includes(label.id),
                )
                .map((tag) => (
                  <label className="product-check" key={tag.id}>
                    <input
                      type="checkbox"
                      disabled={action.pending}
                      checked={card.label_ids.includes(tag.id)}
                      onChange={() => toggleLabel(tag.id)}
                    />{" "}
                    {tag.name}
                    {tag.archived_at && " · Archived"}
                  </label>
                ))}
            </div>
          </details>
        )}
      {writable ? (
        <Field label="Milestone">
          <Select
            value={card.milestone_id ?? ""}
            disabled={action.pending}
            onChange={(event) =>
              void patch({ milestone_id: event.currentTarget.value || null })
            }
          >
            <option value="">No milestone</option>
            {milestones
              .filter(
                (entry) => !entry.archived_at || entry.id === card.milestone_id,
              )
              .map((entry) => (
                <option
                  key={entry.id}
                  value={entry.id}
                  disabled={!!entry.archived_at}
                >
                  {entry.name}
                  {entry.archived_at && " · Archived"}
                </option>
              ))}
          </Select>
        </Field>
      ) : (
        <div className="inspector-property">
          <span>Milestone</span>
          <span>{milestone?.name ?? "None"}</span>
        </div>
      )}
      <details className="product-settings">
        <summary>Card project</summary>
        <ProjectPicker
          scope={scope}
          label="Card project"
          selection={card.project_id ?? null}
          emptyLabel="Inherit Board or Workspace"
          canSelect={writable}
          canManageProjects={canManage}
          onSelect={async (id) => {
            try {
              await patchCard(scope, card, { project_id: id });
            } finally {
              await refresh();
            }
          }}
        />
      </details>
      {parent && (
        <div className="inspector-property">
          <span>Parent</span>
          <Link
            to={cardLink(parent.id)}
            onClick={(event) => open(event, parent.id)}
          >
            {reference(parent)}
          </Link>
        </div>
      )}
      {writable && (
        <Field label="Parent Card">
          <Select
            value={card.parent_card_id ?? ""}
            disabled={action.pending}
            onChange={(event) =>
              void patch({ parent_card_id: event.currentTarget.value || null })
            }
          >
            <option value="">No parent</option>
            {cards
              .filter(
                (item) =>
                  !item.archived_at &&
                  item.id !== card.id &&
                  !children.some(({ id }) => id === item.id),
              )
              .map((item) => (
                <option key={item.id} value={item.id}>
                  {reference(item)}
                </option>
              ))}
          </Select>
        </Field>
      )}
      {card.sub_cards_total > 0 && (
        <div className="inspector-subcards">
          <h4>
            Sub-cards{" "}
            <span className="meta-pill">
              {card.sub_cards_done}/{card.sub_cards_total}
            </span>
          </h4>
          <ul className="inspector-list">
            {children.map((item) => (
              <li key={item.id}>
                <StatusIcon kind={item.category} />
                <Link
                  to={cardLink(item.id)}
                  onClick={(event) => open(event, item.id)}
                >
                  {reference(item)}
                </Link>
              </li>
            ))}
          </ul>
        </div>
      )}
      <ErrorState error={action.error} />
    </section>
  );
}

function Dependencies({
  scope,
  card,
  cards,
  writable,
  refresh,
  cardLink,
  openCard,
}: Model) {
  const action = useAction();
  const dependencies = card.prerequisite_ids;
  async function manage(id: string, remove: boolean) {
    const path = { ...scope, card: card.id, prerequisite: id };
    try {
      checkRevision(
        remove
          ? await api.DELETE(`${cardApi}/dependencies/{prerequisite}`, {
              params: { path, query: { expected_revision: card.revision } },
            })
          : await api.PUT(`${cardApi}/dependencies/{prerequisite}`, {
              params: { path },
              body: { expected_revision: card.revision },
            }),
      );
    } finally {
      await refresh();
    }
  }
  return (
    <section className="inspector-section">
      <h3>Dependencies</h3>
      {!dependencies.length && <p className="muted">No prerequisites.</p>}
      <ul className="inspector-list">
        {dependencies.map((id) => {
          const dependency = cards.find((item) => item.id === id);
          return (
            <li key={id}>
              <Link
                className="meta-pill"
                to={cardLink(id)}
                onClick={(event) => {
                  if (
                    !event.altKey &&
                    !event.ctrlKey &&
                    !event.metaKey &&
                    !event.shiftKey
                  ) {
                    event.preventDefault();
                    openCard(id);
                  }
                }}
              >
                {dependency ? reference(dependency) : "Prerequisite"}
              </Link>
              {writable && (
                <Button
                  aria-label={`Remove ${dependency ? reference(dependency) : "prerequisite"}`}
                  variant="quiet"
                  disabled={action.pending}
                  onClick={() => void action.run(() => manage(id, true))}
                >
                  Remove
                </Button>
              )}
            </li>
          );
        })}
      </ul>
      {writable && (
        <Field label="Add prerequisite">
          <Select
            value=""
            disabled={action.pending}
            onChange={(event) => {
              const id = event.currentTarget.value;
              if (id) void action.run(() => manage(id, false));
            }}
          >
            <option value="">Choose a Card</option>
            {cards
              .filter(
                (item) =>
                  item.id !== card.id &&
                  !item.archived_at &&
                  !dependencies.includes(item.id),
              )
              .map((item) => (
                <option key={item.id} value={item.id}>
                  {reference(item)}
                </option>
              ))}
          </Select>
        </Field>
      )}
      <ErrorState error={action.error} />
    </section>
  );
}

export function CardInspector(model: Model) {
  const {
    scope,
    card,
    columns,
    writable,
    account,
    refresh,
    cardLink,
    people,
    back,
  } = model;
  const comments = useCardComments(scope, card.id);
  const action = useAction();
  const title = useRef<HTMLDivElement>(null);
  const where = useLocation();
  useLayoutEffect(() => {
    if (where.hash !== "#blocking-gate") title.current?.focus();
  }, [card.id, where.hash]);
  const [copied, setCopied] = useState(false);
  const path = { ...scope, card: card.id };
  const following = useQuery({
    queryKey: workspaceKey(scope, "cards", card.id, "follow"),
    enabled: writable,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cardApi}/follow`, { params: { path }, signal }),
      ),
  });
  const followed = readable(following)?.state === "following";
  const save = async (revision: number, changes: Schema<"CardPatch">) => {
    await patchCard(scope, { ...card, revision }, changes);
    await refresh();
  };
  const renderTitle = (title: string) => <h2>{title}</h2>;
  const renderDescription = (text: string) =>
    text.trim() ? (
      <SafeMarkdown body={text} />
    ) : (
      <p className="muted">No description.</p>
    );
  return (
    <div className="inspector-inner">
      <div className="inspector-top" ref={title} tabIndex={-1}>
        <div className="inspector-kicker">
          <StatusIcon kind={card.category} />
          <CardNumber card={card} />
          <span>
            {columns.find(({ id }) => id === card.column_id)?.name ??
              titleCase(card.category)}
          </span>
          <Button variant="quiet" className="inspector-back" onClick={back}>
            Back to Board
          </Button>
        </div>
        {writable ? (
          <RevisionEditor
            label="title"
            value={card.title}
            revision={card.revision}
            render={renderTitle}
            reload={refresh}
            save={(text, revision) => save(revision, { title: text })}
          />
        ) : (
          renderTitle(card.title)
        )}
        {card.archived_at && <p className="muted">Archived Card</p>}
        <div className="product-actions">
          {writable && !!readable(following) && (
            <Button
              variant="quiet"
              disabled={action.pending}
              aria-pressed={followed}
              onClick={() =>
                void action.run(async () => {
                  try {
                    checkRevision(
                      await api.PUT(`${cardApi}/follow`, {
                        params: { path },
                        body: { state: followed ? "unfollowed" : "following" },
                      }),
                    );
                  } finally {
                    await following.refetch();
                  }
                })
              }
            >
              {followed ? "Unfollow Card" : "Follow Card"}
            </Button>
          )}
          <Button
            variant="quiet"
            disabled={action.pending}
            onClick={() =>
              void action.run(async () => {
                await navigator.clipboard.writeText(appUrl(cardLink(card.id)));
                setCopied(true);
              })
            }
          >
            {copied ? "Link copied" : "Copy link"}
          </Button>
        </div>
        <ErrorState error={action.error ?? following.error} />
      </div>
      {card.loop_guard_paused === true && (
        <GuardPaused
          allowResume={writable}
          resume={async (key) => {
            ensureOk(
              (
                await api.POST(`${cardApi}/loop-guard/resume`, {
                  params: {
                    path: { ...scope, card: card.id },
                    header: { "Idempotency-Key": key },
                  },
                })
              ).response,
            );
            await refresh();
          }}
        />
      )}
      <Gate {...model} />
      <Properties {...model} />
      <section className="inspector-section">
        <h3>Description</h3>
        {writable ? (
          <RevisionEditor
            label="description"
            multiline
            value={card.description ?? ""}
            revision={card.revision}
            render={renderDescription}
            reload={refresh}
            save={(text, revision) => save(revision, { description: text })}
          />
        ) : (
          renderDescription(card.description ?? "")
        )}
      </section>
      <Dependencies {...model} />
      <CardAttachments
        scope={scope}
        card={card}
        comments={readable(comments) ?? []}
        account={account}
        writable={writable}
        refresh={refresh}
      />
      <CardDiscussion
        scope={scope}
        card={card}
        account={account}
        people={people}
        writable={writable}
        refresh={refresh}
        cardLink={cardLink}
        comments={comments}
      />
    </div>
  );
}

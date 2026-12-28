import { Tooltip } from "../../components/ui/Tooltip";
import type { ReturnContext } from "./cardNavigation";
import { useCardCommentUploads } from "./useCardCommentUploads";
import { LabelTag, PriorityBadge } from "../../components/ui/Signals";
import { LabelManager } from "../../components/LabelManager";
import { codeLabel, priorityLabels } from "../../i18n/labels";
import { InspectorCollection } from "./InspectorCollection";
import { useLocale } from "../../i18n/provider";
import { AgentBadge, Avatar, MultiSelect } from "../../components/ui";
import { useQuery } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { ActionMenu } from "../../components/ui/ActionMenu";
import { Link, useLocation } from "react-router";
import {
  canMove,
  checkRevision,
  RevisionConflict,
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
  accessLost,
  cardApi,
  priorities,
  readable,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import { GuardPaused } from "../../components/LoopGuard";
import {
  isProjectFailure,
  ProjectFailure,
} from "../../components/ProjectFailure";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Icon,
  Select,
  Textarea,
  Option,
  Combobox,
} from "../../components/ui";
import { StatusIcon } from "../../components/ui/StatusIcon";
import { field, useAction } from "../../components/ui/action";
import { CardNumber, Execution } from "./CardPresentation";
import {
  CardAttachments,
  CardDiscussion,
  CommentComposer,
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
  boardReturn: ReturnContext;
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
  board,
  cards,
  writable,
  columns,
  people,
  scope,
  refresh,
  opening,
  setOpening,
}: Model & { opening: boolean; setOpening: (_next: boolean) => void }) {
  const { t } = useLocale();
  const [revision, setRevision] = useState<number>();
  const [destination, setDestination] = useState<string>();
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
    if (!opening || !writable) return null;
    return (
      <div className="gate-open">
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
          <Field label={t("card.decisionQuestion")}>
            <Textarea
              name="reason"
              required
              disabled={action.pending}
              rows={3}
              placeholder={t("card.whatDecision")}
            />
          </Field>
          <Button type="submit" disabled={action.pending}>
            {t("cardInspector.openGate")}
          </Button>
          <Button
            variant="quiet"
            disabled={action.pending}
            onClick={() => setOpening(false)}
          >
            {t("common.cancel")}
          </Button>
          <ErrorState error={action.error} />
        </form>
      </div>
    );
  }
  const openedBy = gate.opened_by_account_id
    ? (people.roster.find(
        ({ account_id }) => account_id === gate.opened_by_account_id,
      )?.display_name ?? t("chat.authorMember"))
    : gate.opened_by_principal_id
      ? (people.members.find(
          ({ principal_id }) => principal_id === gate.opened_by_principal_id,
        )?.display_name ??
        people.agents.find(
          ({ agent_id }) => agent_id === gate.opened_by_principal_id,
        )?.name ??
        t("card.workspaceContributor"))
      : gate.system_opened
        ? t("notice.system")
        : null;
  const legal = (["ready", "backlog", "cancelled"] as const).filter(
    (category) =>
      (category !== "ready" || satisfied(card, cards)) &&
      columns.some(
        (column) =>
          column.category === category && column.is_default_for_category,
      ),
  );
  const selected = legal.find((value) => value === destination) ?? legal[0];
  const target = columns.find(
    (column) => column.category === selected && column.is_default_for_category,
  )?.name;
  const stale = revision !== undefined && revision !== card.revision;
  const agentOpened =
    !gate.opened_by_account_id && !!gate.opened_by_principal_id;
  const projectFailure =
    (gate.system_opened || agentOpened) && isProjectFailure(gate.reason);
  const executor = gate.system_opened
    ? card.execution_agent_id
    : gate.opened_by_principal_id;
  return (
    <section
      ref={ref}
      tabIndex={-1}
      id="blocking-gate"
      className="inspector-gate"
      aria-label={t("card.requestDecision")}
    >
      <div className="gate-heading">
        <StatusIcon kind="blocked" />
        <strong>{t("card.decision")}</strong>
      </div>
      {projectFailure ? (
        <ProjectFailure
          scope={scope}
          reason={gate.reason}
          project={card.project_id ?? board.project_id}
          machine={
            people.agents.find(({ agent_id }) => agent_id === executor)
              ?.machine_id
          }
        />
      ) : (
        <p>{gate.reason}</p>
      )}
      {(openedBy || owners.length > 0) && (
        <div className="row collab-wrap">
          {openedBy && (
            <small>{t("cardNotes.openedBy", { name: openedBy })}</small>
          )}
          {owners.length > 0 && (
            <small>
              {t("cardNotes.gateAssignee", {
                name: owners.map(({ display_name }) => display_name).join(", "),
              })}
            </small>
          )}
        </div>
      )}
      {writable && revision === undefined && (
        <Button size="sm" onClick={() => setRevision(card.revision)}>
          {t("card.resolveDecision")}
        </Button>
      )}
      {writable && revision !== undefined && (
        <form
          className="product-form"
          onSubmit={(event) => {
            event.preventDefault();
            const form = new FormData(event.currentTarget);
            const destination = legal.find(
              (item) => item === field(form, "destination"),
            );
            if (!destination || stale || action.pending) return;
            void perform(async () =>
              checkRevision(
                await api.POST(`${cardApi}/blocking-gates/{gate}/resolve`, {
                  params: { path: { ...path, gate: gate.id } },
                  body: {
                    destination,
                    expected_revision: revision,
                    note: field(form, "note") || null,
                  },
                }),
              ),
            );
          }}
        >
          <Field label={t("cardInspector.resolveInto")}>
            <Select
              name="destination"
              value={selected}
              onValueChange={setDestination}
              disabled={action.pending}
            >
              {legal.map((category) => (
                <Option key={category} value={category}>
                  {columns.find(
                    (column) =>
                      column.category === category &&
                      column.is_default_for_category,
                  )?.name ?? codeLabel(t, category)}
                </Option>
              ))}
            </Select>
          </Field>
          {!satisfied(card, cards) && (
            <small>
              {t(
                "cardInspector.readyBecomesAvailableWhenPrerequisitesAreComplete",
              )}
            </small>
          )}
          <Field label={t("cardInspector.resolutionNote")}>
            <Textarea name="note" rows={2} disabled={action.pending} />
          </Field>
          {(stale ||
            (action.error instanceof RevisionConflict &&
              action.error.current !== revision)) && (
            <div className="row operation-wrap">
              <p>{t("card.reviewDecision")}</p>
              <Button
                size="sm"
                disabled={!stale || action.pending}
                onClick={() => setRevision(card.revision)}
              >
                {t("card.reviewedDecision")}
              </Button>
            </div>
          )}
          <Button
            className="decision-button"
            type="submit"
            disabled={!target || stale || action.pending}
          >
            {target
              ? t("card.unblockTo", { column: target })
              : t("card.resolveDecision")}
          </Button>
        </form>
      )}
      <ErrorState error={action.error} />
    </section>
  );
}

function PropertyRow({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="property-row">
      <span className="property-label">{label}</span>
      <div className="property-value">{children}</div>
    </div>
  );
}
function Properties({
  requestDecision,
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
}: Model & { requestDecision: (() => void) | undefined }) {
  const { t } = useLocale();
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
  const [managingLabels, setManagingLabels] = useState(false);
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
  const currentColumn = columns.find(({ id }) => id === card.column_id);
  const currentStatus = (
    <span className="property-inline">
      <StatusIcon kind={card.category} />
      {currentColumn?.name ?? codeLabel(t, card.category)}
    </span>
  );
  const allowedColumns = columns.filter((column) => canMove(card, column));
  const assigneeNames =
    assigned.length > 1
      ? assigned.map(({ display_name }) => display_name).join(", ")
      : undefined;
  const multipleAssignees = assigneeNames ? (
    <span className="property-avatars" tabIndex={writable ? undefined : 0}>
      {assigned.slice(0, 3).map((person) => (
        <Avatar key={person.principal_id} name={person.display_name} />
      ))}
      {assigned.length > 3 && <small>+{assigned.length - 3}</small>}
    </span>
  ) : undefined;
  const assignees =
    multipleAssignees ??
    (assigned[0] ? (
      <span className="property-inline">
        <Avatar name={assigned[0].display_name} />
        {assigned[0].display_name}
      </span>
    ) : (
      t(
        card.assignee_principal_ids.length
          ? "cardInspector.noVisibleHumanAssignees"
          : "cardInspector.unassigned",
      )
    ));
  const labelSummary = tags.length ? (
    <span className="property-tags">
      {tags.slice(0, 3).map((tag) => (
        <LabelTag label={tag} key={tag.id} />
      ))}
      {tags.length > 3 && <small>+{tags.length - 3}</small>}
    </span>
  ) : (
    t("cardInspector.none")
  );
  const pick = (label: string) => ({
    className: "property-picker",
    controlSize: "full" as const,
    align: "end" as const,
    "aria-label": label,
    pending: action.pending,
  });
  return (
    <section className="inspector-properties">
      <h3>{t("card.properties")}</h3>
      <PropertyRow label={t("board.column")}>
        {writable &&
        !card.blocking_gate &&
        (allowedColumns.some(({ id }) => id !== card.column_id) ||
          requestDecision) ? (
          <Select
            {...pick(t("board.column"))}
            triggerContent={currentStatus}
            value={card.column_id}
            onValueChange={(id) => {
              if (id === "decision") {
                requestDecision?.();
                return;
              }
              const to = allowedColumns.find((col) => col.id === id);
              if (to)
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
                });
            }}
          >
            {allowedColumns.map((col) => (
              <Option
                key={col.id}
                value={col.id}
                icon={<StatusIcon kind={col.category} />}
              >
                {col.name}
              </Option>
            ))}
            {requestDecision && (
              <Option value="decision">
                {t("cardInspector.openDecisionGate")}
              </Option>
            )}
          </Select>
        ) : (
          currentStatus
        )}
      </PropertyRow>
      <PropertyRow label={t("board.priority")}>
        {writable ? (
          <Select
            {...pick(t("board.priority"))}
            value={card.priority}
            onValueChange={(value) => {
              const priority = priorities.find((item) => item === value);
              if (priority) void patch({ priority });
            }}
          >
            {priorities.map((priority) => (
              <Option
                key={priority}
                value={priority}
                presentation={<PriorityBadge compact priority={priority} />}
              >
                {t(priorityLabels[priority])}
              </Option>
            ))}
          </Select>
        ) : (
          <PriorityBadge compact priority={card.priority} />
        )}
      </PropertyRow>
      <PropertyRow label={t("card.assignees")}>
        {writable && people.members.length ? (
          <MultiSelect
            {...pick(t("card.assignees"))}
            triggerContent={assignees}
            triggerTooltip={assigneeNames}
            addLabel={t("card.addAssignees")}
            values={assigned.map((person) => person.principal_id)}
            options={people.members.map((person) => ({
              value: person.principal_id,
              label: person.display_name,
              icon: <Avatar name={person.display_name} />,
            }))}
            onValuesChange={(humanIds) => {
              const others = card.assignee_principal_ids.filter(
                (id) =>
                  !people.members.some((person) => person.principal_id === id),
              );
              assign([...others, ...humanIds], { kind: "keep" });
            }}
          />
        ) : multipleAssignees ? (
          <Tooltip text={assigneeNames} describe>
            {multipleAssignees}
          </Tooltip>
        ) : (
          assignees
        )}
      </PropertyRow>
      <PropertyRow label={t("card.executionAgent")}>
        {writable ? (
          <Combobox
            {...pick(t("card.executionAgent"))}
            value={card.execution_agent_id ?? ""}
            onValueChange={(agent) => {
              if (!agent)
                assign(card.assignee_principal_ids, { kind: "clear" });
              else
                assign([...new Set([...card.assignee_principal_ids, agent])], {
                  kind: "select",
                  agent_id: agent,
                });
            }}
          >
            <Option value="">{t("cardInspector.none")}</Option>
            {card.execution_agent_id &&
              !people.agents.some(
                ({ agent_id }) => agent_id === card.execution_agent_id,
              ) && (
                <Option value={card.execution_agent_id} disabled>
                  {t("cardInspector.currentAgentUnknown")}
                </Option>
              )}
            {people.agents.map((agent) => (
              <Option
                key={agent.agent_id}
                value={agent.agent_id}
                icon={<AgentBadge name={agent.name} status={agent.presence} />}
                disabled={!agent.credential_active || !agent.owner_can_write}
              >
                {agent.name}
              </Option>
            ))}
          </Combobox>
        ) : card.execution_agent_id ? (
          <Execution full card={card} people={people} />
        ) : (
          t("cardInspector.none")
        )}
      </PropertyRow>
      <PropertyRow label={t("card.labels")}>
        {writable ? (
          <MultiSelect
            {...pick(t("card.labels"))}
            triggerContent={labelSummary}
            addLabel={t("card.addLabels")}
            values={tags.map((tag) => tag.id)}
            options={labels
              .filter(
                (tag) => !tag.archived_at || card.label_ids.includes(tag.id),
              )
              .map((tag) => ({
                value: tag.id,
                label: tag.name,
                presentation: <LabelTag label={tag} />,
                description: tag.archived_at
                  ? t("card.archivedCanRemove")
                  : undefined,
              }))}
            footer={
              <Button variant="quiet" onClick={() => setManagingLabels(true)}>
                {t("labels.manage")}
              </Button>
            }
            onValuesChange={(label_ids) => {
              const hidden = card.label_ids.filter(
                (id) => !labels.some((tag) => tag.id === id),
              );
              void patch({ label_ids: [...hidden, ...label_ids] });
            }}
          />
        ) : (
          labelSummary
        )}
      </PropertyRow>
      {managingLabels && (
        <Dialog
          title={t("labels.manage")}
          open
          close={() => setManagingLabels(false)}
        >
          <LabelManager scope={scope} canWrite={writable} compact />
        </Dialog>
      )}
      <PropertyRow label={t("card.milestone")}>
        {writable ? (
          <Combobox
            {...pick(t("card.milestone"))}
            value={card.milestone_id ?? ""}
            onValueChange={(id) => void patch({ milestone_id: id || null })}
          >
            <Option value="">{t("cardInspector.none")}</Option>
            {milestones
              .filter(
                (entry) => !entry.archived_at || entry.id === card.milestone_id,
              )
              .map((entry) => (
                <Option
                  key={entry.id}
                  value={entry.id}
                  disabled={!!entry.archived_at}
                >
                  {entry.name}
                  {entry.archived_at && t("common.archivedSuffix")}
                </Option>
              ))}
          </Combobox>
        ) : (
          (milestone?.name ?? t("cardInspector.none"))
        )}
      </PropertyRow>
      <details className="property-project">
        <summary>
          <PropertyRow label={t("card.project")}>
            {card.project_id
              ? t("cardInspector.projectOverride")
              : t("cardInspector.inheritBoardOrWorkspace")}
          </PropertyRow>
        </summary>
        <ProjectPicker
          scope={scope}
          label={t("card.project")}
          selection={card.project_id ?? null}
          boardProject={board.project_id ?? null}
          emptyLabel={t("cardInspector.inheritBoardOrWorkspace")}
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
      <ErrorState error={action.error} />
    </section>
  );
}

function CardRelationships({
  scope,
  card,
  cards,
  writable,
  refresh,
  cardLink,
  openCard,
  parentEditing,
  setParentEditing,
}: Model & {
  parentEditing: boolean;
  setParentEditing: (_next: boolean) => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const patch = (changes: Schema<"CardPatch">) =>
    action.run(async () => {
      try {
        await patchCard(scope, card, changes);
      } finally {
        await refresh();
      }
    });
  const children = cards.filter(
    (child) => child.parent_card_id === card.id && !child.archived_at,
  );
  const [addingChild, setAddingChild] = useState(false);
  const ancestors = new Set([card.id]);
  for (
    let id = card.parent_card_id;
    id && !ancestors.has(id);
    id = cards.find((item) => item.id === id)?.parent_card_id ?? null
  ) {
    ancestors.add(id);
  }
  const subcardOptions = cards.filter(
    (item) =>
      !item.archived_at && !item.parent_card_id && !ancestors.has(item.id),
  );
  const parent = cards.find(({ id }) => id === card.parent_card_id);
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
      {parent && (
        <div className="inspector-property">
          <span>{t("card.parent")}</span>
          <Link
            to={cardLink(parent.id)}
            onClick={(event) => open(event, parent.id)}
          >
            {reference(parent)}
          </Link>
        </div>
      )}
      {writable && parentEditing && (
        <Field label={t("card.parentCard")}>
          <Combobox
            value={card.parent_card_id ?? ""}
            disabled={action.pending}
            onValueChange={(nextValue) => {
              void patch({ parent_card_id: nextValue || null });
              setParentEditing(false);
            }}
          >
            <Option value="">{t("card.noParent")}</Option>
            {cards
              .filter(
                (item) =>
                  !item.archived_at &&
                  !ancestors.has(item.id) &&
                  !children.some(({ id }) => id === item.id),
              )
              .map((item) => (
                <Option key={item.id} value={item.id}>
                  {reference(item)}
                </Option>
              ))}
          </Combobox>
        </Field>
      )}
      <InspectorCollection
        title={t("card.children")}
        count={card.sub_cards_total}
        className="inspector-collection--child"
        add={t("card.addSubcard")}
        onAdd={
          writable && subcardOptions.length
            ? () => setAddingChild(!addingChild)
            : undefined
        }
      >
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
      </InspectorCollection>
      {writable && addingChild && (
        <Field label={t("card.addSubcard")}>
          <Combobox
            value=""
            disabled={action.pending}
            onValueChange={(id) => {
              const child = subcardOptions.find((option) => option.id === id);
              if (!child) return;
              void action.run(async () => {
                try {
                  await patchCard(scope, child, { parent_card_id: card.id });
                  setAddingChild(false);
                } finally {
                  await refresh();
                }
              });
            }}
          >
            <Option value="">{t("card.choose")}</Option>
            {subcardOptions.map((child) => (
              <Option key={child.id} value={child.id}>
                {reference(child)}
              </Option>
            ))}
          </Combobox>
        </Field>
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
  const { t } = useLocale();
  const action = useAction();
  const dependencies = card.prerequisite_ids;
  const [adding, setAdding] = useState(false);
  const candidates = cards.filter(
    (item) =>
      item.id !== card.id &&
      !item.archived_at &&
      !dependencies.includes(item.id),
  );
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
    <div>
      <InspectorCollection
        title={t("card.dependencies")}
        count={dependencies.length}
        add={t("card.addDependency")}
        onAdd={
          writable && candidates.length ? () => setAdding(!adding) : undefined
        }
      >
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
                  {dependency
                    ? reference(dependency)
                    : t("cardInspector.prerequisite")}
                </Link>
                {writable && (
                  <Button
                    aria-label={t("common.removeNamed", {
                      name: dependency
                        ? reference(dependency)
                        : t("cardInspector.prerequisite"),
                    })}
                    variant="quiet-danger"
                    disabled={action.pending}
                    onClick={() => void action.run(() => manage(id, true))}
                  >
                    {t("common.remove")}
                  </Button>
                )}
              </li>
            );
          })}
        </ul>
      </InspectorCollection>
      {writable && adding && (
        <Field label={t("card.addDependency")}>
          <Combobox
            value=""
            disabled={action.pending}
            onValueChange={(nextValue) => {
              const id = nextValue;
              if (id)
                void action.run(async () => {
                  await manage(id, false);
                  setAdding(false);
                });
            }}
          >
            <Option value="">{t("card.choose")}</Option>
            {candidates.map((item) => (
              <Option key={item.id} value={item.id}>
                {reference(item)}
              </Option>
            ))}
          </Combobox>
        </Field>
      )}
      <ErrorState error={action.error} />
    </div>
  );
}

export function CardInspector(model: Model) {
  const { t } = useLocale();
  const { scope, card, writable, account, refresh, cardLink, people, back } =
    model;
  const comments = useCardComments(scope, card.id);
  const canPostComment = writable && !accessLost(comments.error);
  const uploads = useCardCommentUploads(
    scope,
    card.id,
    account,
    canPostComment,
  );
  const action = useAction();
  const title = useRef<HTMLElement>(null);
  const where = useLocation();
  const [properties, setProperties] = useState(false);
  useLayoutEffect(() => {
    if (where.hash === "#blocking-gate" || where.hash.startsWith("#comment-"))
      setProperties(false);
    else title.current?.focus();
  }, [card.id, where.hash]);
  const [copied, setCopied] = useState(false);
  const [opening, setOpening] = useState(false);
  const [parentEditing, setParentEditing] = useState(false);
  const canRequest =
    writable &&
    !card.blocking_gate &&
    ["ready", "active", "review"].includes(card.category) &&
    model.columns.some(
      (col) => col.category === "blocked" && col.is_default_for_category,
    );
  const requestDecision = canRequest
    ? () => {
        setProperties(false);
        setOpening(true);
      }
    : undefined;
  const path = { ...scope, card: card.id };
  const following = useQuery({
    queryKey: workspaceKey(scope, "cards", card.id, "follow"),
    meta: { clearOnAccessLoss: true },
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
      <p className="muted">{t("cardInspector.addDescription")}</p>
    );
  const copyLink = () =>
    void action.run(async () => {
      await navigator.clipboard.writeText(appUrl(cardLink(card.id)));
      setCopied(true);
    });
  return (
    <div className="inspector-inner">
      <header className="inspector-kicker" ref={title} tabIndex={-1}>
        <Tooltip text={model.board.name}>
          <bdi className="inspector-board-name" tabIndex={0}>
            {model.board.name}
          </bdi>
        </Tooltip>
        <span aria-hidden="true">/</span>
        <CardNumber card={card} />
        <div className="inspector-actions">
          {!!readable(following) && (
            <Button
              size="sm"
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
              {followed
                ? t("cardInspector.unfollowCard")
                : t("cardInspector.followCard")}
            </Button>
          )}
          <Button
            size="sm"
            variant="quiet"
            className="inspector-copy"
            disabled={action.pending}
            onClick={copyLink}
          >
            {copied
              ? t("cardInspector.linkCopied")
              : t("cardInspector.copyLink")}
          </Button>
          <div className={writable ? undefined : "inspector-mobile-action"}>
            <ActionMenu label={t("common.moreActions")}>
              <Button
                variant="quiet"
                className="inspector-mobile-action"
                disabled={action.pending}
                onClick={copyLink}
              >
                {t("cardInspector.copyLink")}
              </Button>
              {requestDecision && (
                <Button variant="quiet" onClick={requestDecision}>
                  {t("cardInspector.openDecisionGate")}
                </Button>
              )}
              {writable && (
                <Button
                  variant="quiet"
                  onClick={() => setParentEditing(!parentEditing)}
                >
                  {t("cardInspector.setParent")}
                </Button>
              )}
            </ActionMenu>
          </div>
          <Button
            variant="quiet"
            size="sm"
            aria-label={t("common.close")}
            icon={<Icon name="close" />}
            onClick={back}
          />
        </div>
      </header>
      <div className="inspector-layout">
        <div className="inspector-main">
          <div className="inspector-scroll">
            {copied && (
              <p className="inspector-mobile-action muted" role="status">
                {t("cardInspector.linkCopied")}
              </p>
            )}
            <CardAttachments
              scope={scope}
              card={card}
              comments={
                readable(comments)?.pages.flatMap((page) => page.items) ?? []
              }
              account={account}
              uploads={uploads}
              writable={canPostComment}
              refresh={refresh}
            >
              <div className="inspector-top">
                {writable ? (
                  <RevisionEditor
                    label={t("cardInspector.title")}
                    value={card.title}
                    revision={card.revision}
                    render={renderTitle}
                    inline
                    reload={refresh}
                    save={(text, revision) => save(revision, { title: text })}
                  />
                ) : (
                  renderTitle(card.title)
                )}
                <Button
                  variant="quiet"
                  className="inspector-properties-summary"
                  onClick={() => setProperties(true)}
                >
                  <StatusIcon kind={card.category} />
                  {model.columns.find((col) => col.id === card.column_id)
                    ?.name ?? codeLabel(t, card.category)}
                  <span aria-hidden="true">·</span>
                  {t("card.properties")}
                </Button>
                {card.archived_at && (
                  <p className="muted">{t("card.archived")}</p>
                )}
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
              <Gate {...model} opening={opening} setOpening={setOpening} />
              <section className="inspector-description">
                {writable ? (
                  <RevisionEditor
                    label={t("cardInspector.description")}
                    multiline
                    surfaceEdit
                    value={card.description ?? ""}
                    revision={card.revision}
                    render={renderDescription}
                    reload={refresh}
                    save={(text, revision) =>
                      save(revision, { description: text })
                    }
                  />
                ) : (
                  renderDescription(card.description ?? "")
                )}
              </section>
              <div className="inspector-relationships">
                <CardRelationships
                  {...model}
                  parentEditing={parentEditing}
                  setParentEditing={setParentEditing}
                />
                <Dependencies {...model} />
              </div>
            </CardAttachments>
            <CardDiscussion
              scope={scope}
              card={card}
              account={account}
              people={people}
              writable={writable}
              refresh={refresh}
              cardLink={cardLink}
              boardReturn={model.boardReturn}
              comments={comments}
            />
          </div>
          {canPostComment && (
            <div className="inspector-comment-anchor">
              <CommentComposer
                path={path}
                card={card}
                account={account}
                uploads={uploads}
                people={people}
                refresh={refresh}
              />
            </div>
          )}
        </div>
        <aside className="inspector-rail">
          <Properties {...model} requestDecision={requestDecision} />
        </aside>
      </div>
      {properties && (
        <Dialog
          title={t("card.properties")}
          kind="card-properties"
          open
          close={() => setProperties(false)}
        >
          <Properties {...model} requestDecision={requestDecision} />
        </Dialog>
      )}
    </div>
  );
}

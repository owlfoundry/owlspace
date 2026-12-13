import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { api, required, type Schema } from "../../api/session";
import {
  boardApi,
  categories,
  readable,
  titleCase,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import {
  checkRevision,
  patchBoard,
  RevisionConflict,
  type Board,
  type Card,
  type Column,
} from "../../api/boards";
import { GuardThreshold, readThreshold } from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  ErrorState,
  Field,
  Input,
  Select,
} from "../../components/ui/Primitives";
import { field, useAction } from "../../components/ui/action";

export function AddColumn({
  scope,
  board,
  columns,
  refresh,
  close,
}: {
  scope: Scope;
  board: Board;
  columns: Column[];
  refresh: () => Promise<unknown>;
  close: () => void;
}) {
  const action = useAction();
  return (
    <form
      className="product-form"
      onSubmit={(event) => {
        event.preventDefault();
        const form = new FormData(event.currentTarget);
        const category = categories.find(
          (value) => value === field(form, "category"),
        );
        if (!category) return;
        void action.run(async () => {
          checkRevision(
            await api.POST(`${boardApi}/columns`, {
              params: { path: { ...scope, board: board.id } },
              body: {
                expected_board_revision: board.revision,
                name: field(form, "name"),
                category,
                position:
                  Math.max(-1, ...columns.map((column) => column.position)) + 1,
                make_default: !columns.some(
                  (column) =>
                    column.category === category &&
                    column.is_default_for_category,
                ),
              },
            }),
          );
          await refresh();
          close();
        });
      }}
    >
      <Field label="Column name">
        <Input autoFocus name="name" required maxLength={128} />
      </Field>
      <Field label="Category">
        <Select name="category">
          {categories.map((category) => (
            <option key={category} value={category}>
              {titleCase(category)}
            </option>
          ))}
        </Select>
      </Field>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        Create column
      </Button>
    </form>
  );
}
// An edit belongs to the entity, not its latest server revision. Unedited fields
// continue to follow the server, so an explicit retry only reapplies user input.
function SettingsForm<Key extends string>({
  fields,
  fence,
  className = "product-form",
  label,
  disabled,
  refresh,
  commit,
  children,
}: {
  fields: Record<Key, string>;
  fence: string | number | null;
  className?: string;
  label: string;
  disabled?: boolean;
  refresh: () => Promise<unknown>;
  commit: (_values: Record<Key, string>) => Promise<void>;
  children: (
    _values: Record<Key, string>,
    _set: (_key: Key, _value: string) => void,
  ) => ReactNode;
}) {
  const [draft, setDraft] = useState<{
    fence: typeof fence;
    edits: Partial<Record<Key, string>>;
  } | null>(null);
  const [rejectedFence, setRejectedFence] = useState<typeof fence>();
  const action = useAction();
  const values = { ...fields, ...draft?.edits };
  const waitingForCurrent = rejectedFence === fence;
  const conflict =
    !!draft && (rejectedFence !== undefined || draft.fence !== fence);
  function set(key: Key, value: string) {
    const edits: Partial<Record<Key, string>> = { ...draft?.edits };
    if (value === fields[key]) delete edits[key];
    else edits[key] = value;
    setDraft(
      Object.keys(edits).length
        ? { edits, fence: draft ? draft.fence : fence }
        : null,
    );
    if (!Object.keys(edits).length) setRejectedFence(undefined);
  }
  function submit() {
    void action.run(async () => {
      try {
        await commit(values);
      } catch (error) {
        if (!(error instanceof RevisionConflict)) throw error;
        setRejectedFence(fence);
        await refresh();
        return;
      }
      await refresh();
      setDraft(null);
      setRejectedFence(undefined);
    });
  }
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!conflict && draft && !disabled) submit();
      }}
    >
      <fieldset
        className={`settings-fields ${className}`}
        disabled={action.pending || disabled}
      >
        {children(values, set)}
        <Button type="submit" disabled={!draft || conflict}>
          {label}
        </Button>
        {conflict && (
          <div className="product-conflict" role="status">
            <p>Settings changed on the server. Your edits are still here.</p>
            {waitingForCurrent ? (
              <p>Reload to confirm the latest server values before retrying.</p>
            ) : (
              <p>
                Current server values:{" "}
                {Object.entries(fields)
                  .map(
                    ([key, value]) =>
                      `${titleCase(key)}: ${value === "" ? "—" : String(value)}`,
                  )
                  .join(" · ")}
              </p>
            )}
            <div className="product-actions">
              <Button
                type="button"
                onClick={() =>
                  void action.run(async () => {
                    await refresh();
                  })
                }
              >
                Reload / Compare
              </Button>
              <Button
                type="button"
                disabled={waitingForCurrent}
                onClick={(event) => {
                  if (
                    draft &&
                    !disabled &&
                    event.currentTarget.form?.reportValidity()
                  )
                    submit();
                }}
              >
                Retry changes
              </Button>
              <Button
                type="button"
                onClick={() => {
                  setDraft(null);
                  setRejectedFence(undefined);
                }}
              >
                Discard edits
              </Button>
            </div>
          </div>
        )}
      </fieldset>
      <ErrorState error={action.error} />
    </form>
  );
}

function ColumnSettings({
  scope,
  board,
  column,
  refresh,
}: {
  scope: Scope;
  board: Board;
  column: Column;
  refresh: () => Promise<unknown>;
}) {
  return (
    <SettingsForm
      className="column-settings"
      fields={{
        name: column.name,
        order: String(column.position),
        default: column.is_default_for_category ? "yes" : "no",
      }}
      fence={`${board.revision}:${column.revision}`}
      label="Save column"
      refresh={refresh}
      commit={async (values) => {
        checkRevision(
          await api.PATCH(`${boardApi}/columns/{column}`, {
            params: { path: { ...scope, board: board.id, column: column.id } },
            body: {
              expected_board_revision: board.revision,
              expected_column_revision: column.revision,
              name: values.name,
              position: Number(values.order),
              instructions: column.instructions,
              make_default:
                column.is_default_for_category || values.default === "yes",
            },
          }),
        );
      }}
    >
      {(values, set) => (
        <>
          <span className="muted">
            {titleCase(column.category)}
            {column.is_default_for_category ? " · Default" : ""}
          </span>
          <Field label="Name">
            <Input
              value={values.name}
              onChange={(e) => set("name", e.currentTarget.value)}
              required
              maxLength={128}
            />
          </Field>
          <Field label="Order">
            <Input
              type="number"
              min={0}
              value={values.order}
              onChange={(e) => set("order", e.currentTarget.value)}
              required
            />
          </Field>
          <label className="product-check">
            <input
              type="checkbox"
              checked={
                column.is_default_for_category || values.default === "yes"
              }
              disabled={column.is_default_for_category}
              onChange={(e) =>
                set("default", e.currentTarget.checked ? "yes" : "no")
              }
            />{" "}
            Default for category
          </label>
        </>
      )}
    </SettingsForm>
  );
}
function RetireColumn({
  scope,
  board,
  column,
  alternatives,
  cards,
  refresh,
}: {
  scope: Scope;
  board: Board;
  column: Column;
  alternatives: Column[];
  cards: Card[];
  refresh: () => Promise<unknown>;
}) {
  const action = useAction();
  const needTarget = column.is_default_for_category || cards.length > 0;
  if (needTarget && !alternatives.length) return null;
  return (
    <details className="product-settings">
      <summary>Retire {column.name}</summary>
      <form
        className="product-form"
        onSubmit={(event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          const destination = alternatives.find(
            ({ id }) => id === field(data, "destination"),
          );
          if (needTarget && !destination) return;
          void action.run(async () => {
            try {
              checkRevision(
                await api.DELETE(`${boardApi}/columns/{column}`, {
                  params: {
                    path: { ...scope, board: board.id, column: column.id },
                  },
                  body: {
                    expected_board_revision: board.revision,
                    expected_column_revision: column.revision,
                    migration: destination
                      ? {
                          destination: {
                            id: destination.id,
                            revision: destination.revision,
                          },
                          cards: cards.map(({ id, revision }) => ({
                            id,
                            revision,
                          })),
                        }
                      : null,
                  },
                }),
              );
            } finally {
              await refresh();
            }
          });
        }}
      >
        {needTarget ? (
          <p className="muted">
            Move {cards.length} live {cards.length === 1 ? "Card" : "Cards"} to
            another {titleCase(column.category)} column.
          </p>
        ) : (
          <p className="muted">This column is empty.</p>
        )}
        {needTarget && (
          <Field label="Move Cards to">
            <Select name="destination" required>
              <option value="">Choose a column</option>
              {alternatives.map(({ id, name }) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
            </Select>
          </Field>
        )}
        <ErrorState error={action.error} />
        <Button type="submit" variant="danger" disabled={action.pending}>
          Confirm retirement
        </Button>
      </form>
    </details>
  );
}

const optionalNumber = (value: string) => (value === "" ? null : Number(value));

export function BoardSettings({
  scope,
  board,
  columns,
  cards,
  canWrite,
  canManage,
  refresh,
}: {
  scope: Scope;
  board: Board;
  columns: Column[];
  cards: Card[];
  canWrite: boolean;
  canManage: boolean;
  refresh: () => Promise<unknown>;
}) {
  const policy = useQuery({
    queryKey: workspaceKey(scope, "auto-archive"),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${workspaceApi}/auto-archive-policy`, {
          params: { path: scope },
          signal,
        }),
      ),
  });
  const save = (changes: Partial<Schema<"BoardFields">>) =>
    patchBoard(scope, board, changes);
  const guard = useAction();
  const days = readable(policy)?.days;
  const override = board.auto_archive_completed_days_override;
  const effective = override ?? days;
  return (
    <div className="product-form">
      <section>
        <h3>Loop Guard</h3>
        <form
          key={board.revision}
          className="stack"
          onSubmit={(event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            void guard.run(async () => {
              await save({
                loop_guard_warning_override: readThreshold(data, "warning"),
                loop_guard_hard_stop_override: readThreshold(data, "hard_stop"),
              });
              await refresh();
            });
          }}
        >
          <fieldset
            className="collab-fieldset"
            disabled={!canWrite || guard.pending}
          >
            <GuardThreshold
              name="warning"
              label="Warning threshold"
              value={board.loop_guard_warning_override}
              effective={board.effective_loop_guard?.warning}
            />
            <GuardThreshold
              name="hard_stop"
              label="Hard stop threshold"
              value={board.loop_guard_hard_stop_override}
              effective={board.effective_loop_guard?.hard_stop}
            />
          </fieldset>
          <ErrorState error={guard.error} />
          {canWrite && (
            <Button type="submit" disabled={guard.pending}>
              Save Board Loop Guard
            </Button>
          )}
        </form>
      </section>
      <section>
        <h3>Work and attention</h3>
        {canWrite ? (
          <SettingsForm
            fields={{
              name: board.name,
              attention: board.assigned_agent_attention ?? "only_mention",
            }}
            fence={board.revision}
            label="Save Board settings"
            refresh={refresh}
            commit={(values) =>
              save({
                name: values.name,
                assigned_agent_attention:
                  values.attention === "all" ? "all" : "only_mention",
              })
            }
          >
            {(values, set) => (
              <>
                <Field label="Board name">
                  <Input
                    value={values.name}
                    onChange={(e) => set("name", e.currentTarget.value)}
                    required
                    maxLength={128}
                  />
                </Field>
                <Field label="Assigned Agent attention">
                  <Select
                    value={values.attention}
                    onChange={(e) => set("attention", e.currentTarget.value)}
                  >
                    <option value="only_mention">Mentions only</option>
                    <option value="all">All eligible updates</option>
                  </Select>
                </Field>
              </>
            )}
          </SettingsForm>
        ) : (
          <p>
            {board.assigned_agent_attention === "all"
              ? "All eligible updates"
              : "Mentions only"}
          </p>
        )}
      </section>
      {board.effective_loop_guard && (
        <details className="product-settings">
          <summary>Agent wakeup limits</summary>
          <p className="muted">
            {(["warning", "hard_stop"] as const)
              .map((limit) => {
                const threshold = board.effective_loop_guard?.[limit];
                return threshold
                  ? `${titleCase(limit)}: ${threshold.value === 0 ? "off" : threshold.value} (${threshold.source})`
                  : "";
              })
              .join(" · ")}
          </p>
          {canManage && (
            <SettingsForm
              fields={{
                warning: String(board.loop_guard_warning_override ?? ""),
                hard_stop: String(board.loop_guard_hard_stop_override ?? ""),
              }}
              fence={board.revision}
              label="Save wakeup limits"
              refresh={refresh}
              commit={(values) =>
                save({
                  loop_guard_warning_override: optionalNumber(values.warning),
                  loop_guard_hard_stop_override: optionalNumber(
                    values.hard_stop,
                  ),
                })
              }
            >
              {(values, set) => (
                <>
                  <Field label="Warning (0 off; blank inherits)">
                    <Input
                      type="number"
                      min={0}
                      value={values.warning}
                      onChange={(e) => set("warning", e.currentTarget.value)}
                    />
                  </Field>
                  <Field label="Hard stop (0 off; blank inherits)">
                    <Input
                      type="number"
                      min={0}
                      value={values.hard_stop}
                      onChange={(e) => set("hard_stop", e.currentTarget.value)}
                    />
                  </Field>
                </>
              )}
            </SettingsForm>
          )}
        </details>
      )}
      <section>
        <h3>Terminal auto-archive</h3>
        <p className="muted">
          Workspace default:{" "}
          {days === undefined
            ? "unavailable"
            : days === null
              ? "off"
              : `${days} days`}
          . Board:{" "}
          {override == null
            ? "inherited"
            : override === 0
              ? "off (override)"
              : `${override} days override`}
          . Effective:{" "}
          {effective === undefined
            ? "unavailable"
            : effective === null
              ? "off"
              : effective === 0
                ? "off"
                : `${effective} days`}
          . Applies to Done and Cancelled.
        </p>
        {canManage && (
          <>
            <SettingsForm
              className="product-inline"
              fields={{ days: String(days ?? "") }}
              fence={days ?? null}
              disabled={days === undefined}
              label="Save Workspace interval"
              refresh={() => policy.refetch()}
              commit={async (values) => {
                if (days === undefined) return;
                checkRevision(
                  await api.PUT(`${workspaceApi}/auto-archive-policy`, {
                    params: { path: scope },
                    body: {
                      expected_days: days,
                      days: optionalNumber(values.days),
                    },
                  }),
                );
              }}
            >
              {(values, set) => (
                <Field label="Workspace days (blank turns off)">
                  <Input
                    type="number"
                    min={1}
                    value={values.days}
                    onChange={(e) => set("days", e.currentTarget.value)}
                  />
                </Field>
              )}
            </SettingsForm>
            <SettingsForm
              className="product-inline"
              fields={{ days: String(override ?? "") }}
              fence={board.revision}
              label="Save Board interval"
              refresh={refresh}
              commit={(values) =>
                save({
                  auto_archive_completed_days_override: optionalNumber(
                    values.days,
                  ),
                })
              }
            >
              {(values, set) => (
                <Field label="Board days (0 turns off; blank inherits)">
                  <Input
                    type="number"
                    min={0}
                    value={values.days}
                    onChange={(e) => set("days", e.currentTarget.value)}
                  />
                </Field>
              )}
            </SettingsForm>
          </>
        )}
        <ErrorState error={policy.error} />
      </section>
      <details className="product-settings">
        <summary>Board project</summary>
        <ProjectPicker
          scope={scope}
          label="Board project"
          emptyLabel="Inherit Workspace default"
          selection={board.project_id ?? null}
          canSelect={canWrite}
          canManageProjects={canWrite}
          onSelect={async (id) => {
            await patchBoard(scope, board, { project_id: id });
            await refresh();
          }}
        />
      </details>
      <details className="product-settings">
        <summary>Columns</summary>
        {columns.map((column) =>
          canWrite ? (
            <div key={column.id}>
              <ColumnSettings
                scope={scope}
                board={board}
                column={column}
                refresh={refresh}
              />
              <RetireColumn
                scope={scope}
                board={board}
                column={column}
                alternatives={columns.filter(
                  (item) =>
                    item.id !== column.id && item.category === column.category,
                )}
                cards={cards.filter((card) => card.column_id === column.id)}
                refresh={refresh}
              />
            </div>
          ) : (
            <p key={column.id}>
              {column.name} · {titleCase(column.category)}
            </p>
          ),
        )}
      </details>
    </div>
  );
}

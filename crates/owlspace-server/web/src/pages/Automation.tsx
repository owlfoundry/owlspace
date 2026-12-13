import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { useSearchParams } from "react-router";
import { boardsOptions, columnsOptions, usePeople } from "../api/boards";
import { ApiError, api, required, type Schema } from "../api/session";
import {
  readable,
  titleCase,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import { refreshWorkspace } from "../api/ws";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Select,
  Skeleton,
  Textarea,
} from "../components/ui/Primitives";
import {
  field,
  isRevisionConflict,
  useAction,
  useRevisionDraft,
} from "../components/ui/action";
import { EditConflict, RevisionDelete } from "../components/ui/RevisionDialogs";
import { isReadOnly, WorkspaceHeading, type WorkspaceProps } from "./Workspace";

const schedules = `${workspaceApi}/schedules` as const;
const triggers = `${workspaceApi}/event-triggers` as const;
const scheduleApi = `${schedules}/{schedule}` as const;
const triggerApi = `${triggers}/{trigger}` as const;
const events = [
  "card.created",
  "card.moved",
  "card.commented",
  "card.comment_updated",
  "card.comment_deleted",
  "card.ready_unassigned",
  "card.prerequisite_reopened",
] as const;
type Kind = "schedule" | "event_trigger";
type Config = Schema<"Schedule"> | Schema<"EventTrigger">;
type Agent = Schema<"AgentRegistration">;
type Change = "pause" | "resume" | "delete";
const time = (value: string) =>
  new Date(value).toLocaleString(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  });
const agentLabel = (agents: Agent[], id: string) =>
  agents.find((agent) => agent.agent_id === id)?.name ?? id;

function useRequestKey() {
  const submission = useRef<{ signature: string; key: string } | undefined>(
    undefined,
  );
  return async (
    signature: string,
    write: (_header: { "Idempotency-Key": string }) => Promise<void>,
  ) => {
    const key =
      submission.current?.signature === signature
        ? submission.current.key
        : crypto.randomUUID();
    submission.current = { signature, key };
    try {
      await write({ "Idempotency-Key": key });
      submission.current = undefined;
    } catch (error) {
      if (error instanceof ApiError && error.status < 500)
        submission.current = undefined;
      throw error;
    }
  };
}

function TargetOrder({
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
              <span>
                <bdi>{index + 1}.</bdi> {agentLabel(agents, id)}
              </span>
              <div className="row collab-wrap">
                <Button
                  variant="quiet"
                  disabled={!index}
                  aria-label={`Move ${agentLabel(agents, id)} up`}
                  onClick={() => move(index, -1)}
                >
                  Up
                </Button>
                <Button
                  variant="quiet"
                  disabled={index === ids.length - 1}
                  aria-label={`Move ${agentLabel(agents, id)} down`}
                  onClick={() => move(index, 1)}
                >
                  Down
                </Button>
                <Button
                  variant="quiet"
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
          <Select
            value=""
            onChange={({ target }) => {
              if (target.value) set([...ids, target.value]);
            }}
          >
            <option value="">Select an Agent</option>
            {remaining.map((agent) => (
              <option key={agent.agent_id} value={agent.agent_id}>
                {agent.name}
              </option>
            ))}
          </Select>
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

function EditAutomation({
  scope,
  kind,
  entry: latest,
  agents,
  close,
}: {
  scope: Scope;
  kind: Kind;
  entry?: Config;
  agents: Agent[];
  close: () => void;
}) {
  const action = useAction();
  const withKey = useRequestKey();
  const draft = useRevisionDraft(latest);
  const entry = draft.initial;
  const isSchedule = kind === "schedule";
  const priorSchedule = entry && "timing" in entry ? entry : undefined;
  const priorTrigger = entry && "event_type" in entry ? entry : undefined;
  const [timing, setTiming] = useState<Schema<"ScheduleTiming">["kind"]>(
    priorSchedule?.timing.kind ?? "interval",
  );
  const [targetIds, setTargetIds] = useState(entry?.target_agent_ids ?? []);
  const [board, setBoard] = useState(entry?.board_id ?? "");
  const [eventType, setEventType] = useState(
    priorTrigger?.event_type ?? events[0],
  );
  const [toColumnId, setToColumnId] = useState(
    priorTrigger?.to_column_id ?? "",
  );
  const boards = useQuery(boardsOptions(scope));
  const columns = useQuery({
    ...columnsOptions(scope, board),
    enabled: !isSchedule && !!board && eventType === "card.moved",
  });
  const destinations = readable(columns) ?? [];
  const refresh = () => refreshWorkspace(scope, "automation");
  return (
    <Dialog
      open
      close={close}
      title={`${entry ? "Edit" : "Create"} ${isSchedule ? "schedule" : "event trigger"}`}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (draft.conflicted) return;
          const data = new FormData(event.currentTarget);
          const base = {
            name: field(data, "name"),
            board_id: board || null,
            target_agent_ids: targetIds,
          };
          void action.run(async () => {
            try {
              if (isSchedule) {
                const once = field(data, "once");
                const scheduleTiming: Schema<"ScheduleTiming"> =
                  timing === "cron"
                    ? { kind: timing, cron_expr: field(data, "cron") }
                    : timing === "once"
                      ? {
                          kind: timing,
                          once_at: new Date(`${once}Z`).toISOString(),
                        }
                      : {
                          kind: timing,
                          interval_seconds: Number(field(data, "interval")),
                        };
                const body: Schema<"ScheduleFields"> = {
                  ...base,
                  card_id:
                    priorSchedule?.board_id === base.board_id
                      ? (priorSchedule?.card_id ?? null)
                      : null,
                  timing: scheduleTiming,
                  timezone: field(data, "timezone"),
                  prompt: field(data, "instructions"),
                  failure_limit: Number(field(data, "failure")),
                };
                await withKey(
                  JSON.stringify([draft.revision, body]),
                  async (header) => {
                    required(
                      entry
                        ? await api.PATCH(scheduleApi, {
                            params: {
                              path: { ...scope, schedule: entry.id },
                              header,
                            },
                            body: {
                              ...body,
                              expected_revision:
                                draft.revision ?? entry.revision,
                            },
                          })
                        : await api.POST(schedules, {
                            params: { path: scope, header },
                            body,
                          }),
                    );
                  },
                );
              } else {
                const body: Schema<"EventTriggerFields"> = {
                  ...base,
                  event_type: eventType,
                  instructions: field(data, "instructions"),
                  to_column_id: toColumnId || null,
                };
                await withKey(
                  JSON.stringify([draft.revision, body]),
                  async (header) => {
                    required(
                      entry
                        ? await api.PATCH(triggerApi, {
                            params: {
                              path: { ...scope, trigger: entry.id },
                              header,
                            },
                            body: {
                              ...body,
                              expected_revision:
                                draft.revision ?? entry.revision,
                            },
                          })
                        : await api.POST(triggers, {
                            params: { path: scope, header },
                            body,
                          }),
                    );
                  },
                );
              }
            } catch (error) {
              if (entry && isRevisionConflict(error)) {
                draft.reject();
                await refresh();
                return;
              }
              throw error;
            }
            close();
            await refresh();
          });
        }}
      >
        <Field label="Name">
          <Input
            name="name"
            required
            maxLength={128}
            defaultValue={entry?.name ?? ""}
          />
        </Field>
        <Field label="Board scope">
          <Select
            value={board}
            onChange={({ target }) => {
              setBoard(target.value);
              setToColumnId("");
            }}
          >
            <option value="">Whole Workspace</option>
            {board && !readable(boards)?.some(({ id }) => id === board) && (
              <option value={board}>Current Board</option>
            )}
            {readable(boards)?.map((item) => (
              <option value={item.id} key={item.id}>
                {item.name}
              </option>
            ))}
          </Select>
        </Field>
        {isSchedule ? (
          <>
            <Field label="Timing">
              <Select
                value={timing}
                onChange={({ target }) =>
                  setTiming(
                    target.value === "once"
                      ? "once"
                      : target.value === "cron"
                        ? "cron"
                        : "interval",
                  )
                }
              >
                <option value="interval">Repeating interval</option>
                <option value="once">Once</option>
                <option value="cron">Cron</option>
              </Select>
            </Field>
            {timing === "interval" && (
              <Field label="Interval seconds">
                <Input
                  name="interval"
                  type="number"
                  min="1"
                  step="1"
                  required
                  defaultValue={
                    priorSchedule?.timing.kind === "interval"
                      ? priorSchedule.timing.interval_seconds
                      : 3600
                  }
                />
              </Field>
            )}
            {timing === "once" && (
              <Field label="Run at (UTC)">
                <Input
                  name="once"
                  type="datetime-local"
                  required
                  defaultValue={
                    priorSchedule?.timing.kind === "once"
                      ? new Date(priorSchedule.timing.once_at)
                          .toISOString()
                          .slice(0, 16)
                      : ""
                  }
                />
              </Field>
            )}
            {timing === "cron" && (
              <Field label="Cron expression">
                <Input
                  name="cron"
                  required
                  defaultValue={
                    priorSchedule?.timing.kind === "cron"
                      ? priorSchedule.timing.cron_expr
                      : "0 9 * * 1-5"
                  }
                />
              </Field>
            )}
            <div className="collab-form-grid">
              <Field label="Timezone">
                <Input
                  name="timezone"
                  required
                  defaultValue={priorSchedule?.timezone ?? "UTC"}
                />
              </Field>
              <Field label="Failure limit">
                <Input
                  name="failure"
                  type="number"
                  min="1"
                  step="1"
                  required
                  defaultValue={priorSchedule?.failure_limit ?? 3}
                />
              </Field>
            </div>
          </>
        ) : (
          <>
            <Field label="Event">
              <Select
                value={eventType}
                onChange={({ target }) => {
                  setEventType(target.value);
                  setToColumnId("");
                }}
              >
                {events.map((event) => (
                  <option value={event} key={event}>
                    {event}
                  </option>
                ))}
              </Select>
            </Field>
            {!!board && eventType === "card.moved" && (
              <Field label="Destination column">
                <Select
                  value={toColumnId}
                  onChange={({ target }) => setToColumnId(target.value)}
                >
                  <option value="">Any column</option>
                  {toColumnId &&
                    !destinations.some(({ id }) => id === toColumnId) && (
                      <option value={toColumnId}>
                        {columns.isPending
                          ? "Loading current column…"
                          : "Current column"}
                      </option>
                    )}
                  {destinations.map((column) => (
                    <option key={column.id} value={column.id}>
                      {column.name}
                    </option>
                  ))}
                </Select>
              </Field>
            )}
          </>
        )}
        <Field label={isSchedule ? "Prompt" : "Instructions"}>
          <Textarea
            name="instructions"
            required
            rows={3}
            defaultValue={
              priorSchedule?.prompt ?? priorTrigger?.instructions ?? ""
            }
          />
        </Field>
        <TargetOrder
          agents={agents}
          ids={targetIds}
          set={setTargetIds}
          disabled={action.pending}
        />
        {draft.conflicted && latest && draft.revision !== undefined && (
          <EditConflict
            revision={draft.revision}
            latestRevision={latest.revision}
            acceptLatest={draft.acceptLatest}
            refresh={refresh}
          >
            <dl className="collab-facts">
              <dt>Name</dt>
              <dd>{latest.name}</dd>
              <dt>Board scope</dt>
              <dd>
                {latest.board_id
                  ? (readable(boards)?.find(({ id }) => id === latest.board_id)
                      ?.name ?? latest.board_id)
                  : "Whole Workspace"}
              </dd>
              <dt>Target order</dt>
              <dd>
                {latest.target_agent_ids
                  .map((id) => agentLabel(agents, id))
                  .join(", ")}
              </dd>
              {"timing" in latest ? (
                <>
                  <dt>Timing</dt>
                  <dd>
                    {latest.timing.kind === "cron"
                      ? latest.timing.cron_expr
                      : latest.timing.kind === "once"
                        ? time(latest.timing.once_at)
                        : `Every ${latest.timing.interval_seconds} seconds`}{" "}
                    · {latest.timezone}
                  </dd>
                  <dt>Failure limit</dt>
                  <dd>{latest.failure_limit}</dd>
                  <dt>Prompt</dt>
                  <dd>{latest.prompt}</dd>
                </>
              ) : (
                <>
                  <dt>Event</dt>
                  <dd>{latest.event_type}</dd>
                  {latest.event_type === "card.moved" && (
                    <>
                      <dt>Destination column</dt>
                      <dd>
                        {latest.to_column_id
                          ? (destinations.find(
                              ({ id }) => id === latest.to_column_id,
                            )?.name ?? latest.to_column_id)
                          : "Any column"}
                      </dd>
                    </>
                  )}
                  <dt>Instructions</dt>
                  <dd>{latest.instructions}</dd>
                </>
              )}
            </dl>
          </EditConflict>
        )}
        <ErrorState error={action.error ?? boards.error ?? columns.error} />
        <Button
          type="submit"
          variant="primary"
          disabled={action.pending || draft.conflicted || !targetIds.length}
        >
          {entry
            ? "Save changes"
            : isSchedule
              ? "Create schedule"
              : "Create event trigger"}
        </Button>
      </form>
    </Dialog>
  );
}

function History({
  scope,
  kind,
  entry,
  agents,
  close,
}: {
  scope: Scope;
  kind: Kind;
  entry: Config;
  agents: Agent[];
  close: () => void;
}) {
  const [changes, setChanges] = useState(false);
  const runs = useInfiniteQuery({
    queryKey: workspaceKey(scope, "automation", kind, entry.id, "runs"),
    enabled: !changes,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) => {
      const query = pageParam ? { cursor: pageParam } : {};
      if (kind === "schedule")
        return required(
          await api.GET(`${scheduleApi}/runs`, {
            params: { path: { ...scope, schedule: entry.id }, query },
            signal,
          }),
        );
      return required(
        await api.GET(`${triggerApi}/runs`, {
          params: { path: { ...scope, trigger: entry.id }, query },
          signal,
        }),
      );
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const activity = useInfiniteQuery({
    queryKey: workspaceKey(scope, "automation", kind, "changes"),
    enabled: changes,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(`${workspaceApi}/events`, {
          params: {
            path: scope,
            query: {
              resource_kind: kind,
              limit: 100,
              ...(pageParam ? { cursor: pageParam } : {}),
            },
          },
          signal,
        }),
      ),
    getNextPageParam: (page) =>
      page.next_cursor === page.snapshot_cursor ? undefined : page.next_cursor,
  });
  const history =
    readable(activity)
      ?.pages.flatMap((page) => page.events)
      .filter(({ resource_id }) => resource_id === entry.id)
      .reverse() ?? [];
  const executions =
    readable(runs)?.pages.flatMap((page) => [...page.runs]) ?? [];
  const view = changes ? activity : runs;
  return (
    <Dialog open title={`${entry.name} · History`} close={close}>
      <nav className="collab-tabs row" aria-label="History type">
        <Button
          variant="quiet"
          aria-pressed={!changes}
          onClick={() => setChanges(false)}
        >
          Run history
        </Button>
        <Button
          variant="quiet"
          aria-pressed={changes}
          onClick={() => setChanges(true)}
        >
          Change history
        </Button>
      </nav>
      <ErrorState error={view.error} />
      {view.isPending ? (
        <Skeleton label="Loading history" />
      ) : changes ? (
        <ul className="collab-list">
          {history.map((event) => (
            <li className="collab-item" key={event.event_id}>
              <strong>
                {titleCase(
                  event.event_type.split(".").at(-1) ?? event.event_type,
                )}
              </strong>
              <span className="meta">
                {time(event.occurred_at)} · Revision{" "}
                {event.resource_revision ?? "—"}
              </span>
            </li>
          ))}
          {!history.length && (
            <li className="collab-item muted">
              No changes in these retained events.
            </li>
          )}
        </ul>
      ) : (
        <ul className="collab-list">
          {executions.map((run) => (
            <li className="collab-item" key={run.id}>
              <div className="row spread collab-wrap">
                <strong>
                  {run.selected_agent_id
                    ? agentLabel(agents, run.selected_agent_id)
                    : "No Agent selected"}
                </strong>
                <Pill>{titleCase(run.state)}</Pill>
              </div>
              <span className="meta">
                {time(run.created_at)}
                {run.reason && ` · ${titleCase(run.reason)}`}
              </span>
            </li>
          ))}
          {!executions.length && (
            <li className="collab-item muted">No runs recorded.</li>
          )}
        </ul>
      )}
      {view.hasNextPage && (
        <Button
          disabled={view.isFetchingNextPage}
          onClick={() => void view.fetchNextPage()}
        >
          Load more {changes ? "changes" : "runs"}
        </Button>
      )}
    </Dialog>
  );
}

function Entry({
  scope,
  kind,
  entry,
  agents,
  writable,
}: {
  scope: Scope;
  kind: Kind;
  entry: Config;
  agents: Agent[];
  writable: boolean;
}) {
  const [dialog, setDialog] = useState<"edit" | "history" | "delete">();
  const action = useAction();
  const withKey = useRequestKey();
  const refresh = () => refreshWorkspace(scope, "automation");
  async function change(operation: Change, revision: number) {
    await withKey(`${operation}:${revision}`, async (header) => {
      const body = { expected_revision: revision };
      if (kind === "schedule") {
        const request = {
          params: { path: { ...scope, schedule: entry.id }, header },
          body,
        };
        required(
          operation === "delete"
            ? await api.DELETE(scheduleApi, request)
            : operation === "pause"
              ? await api.POST(`${scheduleApi}/pause`, request)
              : await api.POST(`${scheduleApi}/resume`, request),
        );
      } else {
        const request = {
          params: { path: { ...scope, trigger: entry.id }, header },
          body,
        };
        required(
          operation === "delete"
            ? await api.DELETE(triggerApi, request)
            : operation === "pause"
              ? await api.POST(`${triggerApi}/pause`, request)
              : await api.POST(`${triggerApi}/resume`, request),
        );
      }
    });
  }
  const detail =
    "timing" in entry
      ? entry.timing.kind === "cron"
        ? `Cron · ${entry.timing.cron_expr} · ${entry.timezone}`
        : entry.timing.kind === "once"
          ? `Once · ${time(entry.timing.once_at)}`
          : `Every ${entry.timing.interval_seconds} seconds`
      : entry.event_type;
  return (
    <li className="collab-item">
      <div className="row collab-wrap spread">
        <div className="collab-name">
          <strong>{entry.name}</strong>
          <span className="meta">{detail}</span>
        </div>
        <Pill>{titleCase(entry.state)}</Pill>
      </div>
      <ol className="automation-targets" aria-label="Target order">
        {entry.target_agent_ids.map((id) => (
          <li key={id}>{agentLabel(agents, id)}</li>
        ))}
      </ol>
      <div className="row collab-wrap">
        <Button onClick={() => setDialog("history")}>History</Button>
        {writable && entry.state !== "deleted" && (
          <>
            <Button onClick={() => setDialog("edit")}>Edit</Button>
            {(entry.state === "active" || entry.state === "paused") && (
              <Button
                disabled={action.pending}
                onClick={() =>
                  void action.run(async () => {
                    await change(
                      entry.state === "active" ? "pause" : "resume",
                      entry.revision,
                    );
                    await refresh();
                  })
                }
              >
                {entry.state === "active" ? "Pause" : "Resume"}
              </Button>
            )}
            <Button variant="quiet" onClick={() => setDialog("delete")}>
              Delete
            </Button>
          </>
        )}
      </div>
      <ErrorState error={action.error} />
      {dialog === "edit" && (
        <EditAutomation
          scope={scope}
          kind={kind}
          entry={entry}
          agents={agents}
          close={() => setDialog(undefined)}
        />
      )}
      {dialog === "history" && (
        <History
          scope={scope}
          kind={kind}
          entry={entry}
          agents={agents}
          close={() => setDialog(undefined)}
        />
      )}
      {dialog === "delete" && (
        <RevisionDelete
          revision={entry.revision}
          close={() => setDialog(undefined)}
          title="Delete automation"
          label="Delete automation"
          remove={(revision) => change("delete", revision)}
          refresh={refresh}
        >
          <p>
            Delete <strong>{entry.name}</strong> and stop future runs?
          </p>
        </RevisionDelete>
      )}
    </li>
  );
}

export function Automation({ org, workspace }: WorkspaceProps) {
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const [search, setSearch] = useSearchParams();
  const [create, setCreate] = useState(false);
  const kind = search.get("show") === "triggers" ? "event_trigger" : "schedule";
  const isSchedule = kind === "schedule";
  const { agents } = usePeople(scope);
  const query = useQuery({
    queryKey: workspaceKey(scope, "automation", kind),
    queryFn: async ({ signal }): Promise<Config[]> =>
      required<Config[]>(
        isSchedule
          ? await api.GET(schedules, { params: { path: scope }, signal })
          : await api.GET(triggers, { params: { path: scope }, signal }),
      ),
  });
  const items = readable(query) ?? [];
  return (
    <div className="collab-surface">
      <WorkspaceHeading
        title="Automation"
        detail="Schedule Agent work and respond to Workspace events."
      >
        {writable && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            {isSchedule ? "Create schedule" : "Create event trigger"}
          </Button>
        )}
      </WorkspaceHeading>
      <nav className="collab-tabs row" aria-label="Automation type">
        <Button
          variant="quiet"
          aria-pressed={isSchedule}
          onClick={() => setSearch({})}
        >
          Schedules
        </Button>
        <Button
          variant="quiet"
          aria-pressed={!isSchedule}
          onClick={() => setSearch({ show: "triggers" })}
        >
          Event triggers
        </Button>
      </nav>
      <ErrorState error={query.error} />
      {query.isPending ? (
        <Skeleton label="Loading automation" />
      ) : items.length ? (
        <ul className="collab-list">
          {items.map((entry) => (
            <Entry
              key={entry.id}
              scope={scope}
              kind={kind}
              entry={entry}
              agents={agents}
              writable={writable}
            />
          ))}
        </ul>
      ) : (
        <EmptyState
          title={isSchedule ? "No schedules" : "No event triggers"}
          detail={
            isSchedule
              ? "Set a time and ordered Agent targets to run work."
              : "Choose a Card event and the Agents that should respond."
          }
        />
      )}
      {create && (
        <EditAutomation
          scope={scope}
          kind={kind}
          agents={agents}
          close={() => setCreate(false)}
        />
      )}
    </div>
  );
}

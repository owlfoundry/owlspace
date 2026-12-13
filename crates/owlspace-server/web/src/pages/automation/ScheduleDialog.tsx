import { draftLocked } from "../../components/ui/draft-lock";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { boardsOptions, columnsOptions } from "../../api/boards";
import { api, required, type Schema } from "../../api/session";
import { readable, type Scope } from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import {
  Button,
  Dialog,
  ErrorState,
  Input,
  NumberStepper,
  Textarea,
  SettingsCard,
  SettingRow,
  FormActions,
  Combobox,
  Option,
} from "../../components/ui";
import {
  field,
  isRevisionConflict,
  useAction,
  useRevisionDraft,
} from "../../components/ui/action";
import { EditConflict } from "../../components/ui/RevisionDialogs";
import {
  type Kind,
  type Config,
  type Agent,
  useRequestKey,
  events,
  scheduleApi,
  schedules,
  triggerApi,
  triggers,
  agentLabel,
  time,
} from "./model";
import { TargetOrder } from "./TargetOrder";
import { TimingPicker } from "./TimingPicker";
import { TriggerFields } from "./TriggerDialog";
import { scheduleTiming } from "./timing";

export function EditAutomation({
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
  const locked = draftLocked(action.pending, draft.conflicted);
  const entry = draft.initial;
  const isSchedule = kind === "schedule";
  const priorSchedule = entry && "timing" in entry ? entry : undefined;
  const priorTrigger = entry && "event_type" in entry ? entry : undefined;
  const [timing, setTiming] = useState<Schema<"ScheduleTiming">["kind"]>(
    priorSchedule?.timing.kind ?? "interval",
  );
  const [failureLimit, setFailureLimit] = useState(
    String(priorSchedule?.failure_limit ?? 3),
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
          if (locked) return;
          const data = new FormData(event.currentTarget);
          const base = {
            name: field(data, "name"),
            board_id: board || null,
            target_agent_ids: targetIds,
          };
          void action.run(async () => {
            try {
              if (isSchedule) {
                const timingPayload = scheduleTiming(
                  timing,
                  field(data, timing),
                );
                const body: Schema<"ScheduleFields"> = {
                  ...base,
                  card_id:
                    priorSchedule?.board_id === base.board_id
                      ? (priorSchedule?.card_id ?? null)
                      : null,
                  timing: timingPayload,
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
        <fieldset
          className="operation-fieldset stack"
          disabled={action.pending}
        >
          <SettingsCard
            title={isSchedule ? "Schedule details" : "Trigger details"}
          >
            <SettingRow label="Name">
              <Input
                name="name"
                required
                maxLength={128}
                defaultValue={entry?.name ?? ""}
              />
            </SettingRow>
            <SettingRow label="Board scope">
              <Combobox
                value={board}
                disabled={action.pending}
                onValueChange={(next) => {
                  setBoard(next);
                  setToColumnId("");
                }}
              >
                <Option value="">Whole Workspace</Option>
                {board && !readable(boards)?.some(({ id }) => id === board) && (
                  <Option value={board}>Current Board</Option>
                )}
                {readable(boards)?.map((item) => (
                  <Option value={item.id} key={item.id}>
                    {item.name}
                  </Option>
                ))}
              </Combobox>
            </SettingRow>
            {isSchedule ? (
              <>
                <TimingPicker
                  prior={priorSchedule?.timing}
                  disabled={action.pending}
                  mode={timing}
                  setMode={setTiming}
                />
                <SettingRow label="Timezone">
                  <Input
                    name="timezone"
                    required
                    defaultValue={priorSchedule?.timezone ?? "UTC"}
                  />
                </SettingRow>
                <SettingRow label="Failure limit">
                  <NumberStepper
                    name="failure"
                    label="Failure limit"
                    min={1}
                    required
                    value={failureLimit}
                    onChange={setFailureLimit}
                    disabled={action.pending}
                  />
                </SettingRow>
              </>
            ) : (
              <TriggerFields
                eventType={eventType}
                disabled={action.pending}
                board={board}
                toColumnId={toColumnId}
                destinations={destinations}
                loading={columns.isPending}
                setEventType={setEventType}
                setToColumnId={setToColumnId}
              />
            )}
            <SettingRow label={isSchedule ? "Prompt" : "Instructions"}>
              <Textarea
                name="instructions"
                required
                rows={3}
                defaultValue={
                  priorSchedule?.prompt ?? priorTrigger?.instructions ?? ""
                }
              />
            </SettingRow>
          </SettingsCard>
          <TargetOrder
            agents={agents}
            ids={targetIds}
            set={setTargetIds}
            disabled={action.pending}
          />
        </fieldset>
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
        <FormActions>
          <Button
            type="submit"
            variant="primary"
            disabled={locked || !targetIds.length}
          >
            {entry
              ? "Save changes"
              : isSchedule
                ? "Create schedule"
                : "Create event trigger"}
          </Button>
        </FormActions>
      </form>
    </Dialog>
  );
}

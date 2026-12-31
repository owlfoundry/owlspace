import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { draftLocked } from "../../components/ui/draft-lock";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { boardsOptions, cardOptions, columnsOptions } from "../../api/boards";
import { attachmentUsageOptions } from "../../api/attachments";
import { isScheduleIntervalQuota } from "../../components/ui/Surface";
import { api, QuotaError, required, type Schema } from "../../api/session";
import { readable, type Scope } from "../../api/workspace";
import { refreshWorkspace } from "../../api/ws";
import {
  Button,
  Dialog,
  ErrorState,
  Input,
  NumberStepper,
  Textarea,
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
} from "./model";
import { TargetOrder } from "./TargetOrder";
import { TimingPicker } from "./TimingPicker";
import { TriggerFields } from "./TriggerDialog";
import { scheduleTiming, schedulePreview } from "./timing";

export function EditAutomation({
  scope,
  kind,
  entry: latest,
  agents,
  agentsReady,
  close,
}: {
  scope: Scope;
  kind: Kind;
  entry?: Config;
  agents: Agent[];
  agentsReady: boolean;
  close: () => void;
}) {
  const { locale, t } = useLocale();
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
  const [timezone, setTimezone] = useState(priorSchedule?.timezone ?? "UTC");
  const [failureLimit, setFailureLimit] = useState(
    String(priorSchedule?.failure_limit ?? 3),
  );
  const [targetIds, setTargetIds] = useState(entry?.target_agent_ids ?? []);
  const [acceptedSchedule, setAcceptedSchedule] = useState(priorSchedule);
  const [boardOverride, setBoardOverride] = useState<string>();
  const anchorBoard =
    (isSchedule ? acceptedSchedule?.board_id : priorTrigger?.board_id) ?? "";
  const board = boardOverride ?? anchorBoard;
  const [eventType, setEventType] = useState(
    priorTrigger?.event_type ?? events[0],
  );
  const [toColumnId, setToColumnId] = useState(
    priorTrigger?.to_column_id ?? "",
  );
  const cardId = acceptedSchedule?.card_id;
  const keepsCard = !!cardId && boardOverride === undefined;
  const latestCardId =
    latest && "timing" in latest ? latest.card_id : undefined;
  const latestCardQuery = useQuery({
    ...cardOptions(scope, latestCardId ?? ""),
    enabled: draft.conflicted && !!latestCardId,
  });
  const latestCard = readable(latestCardQuery);
  const cardQuery = useQuery({
    ...cardOptions(scope, cardId ?? ""),
    enabled: !!cardId,
  });
  const card = readable(cardQuery);
  const boards = useQuery(boardsOptions(scope));
  const columns = useQuery({
    ...columnsOptions(scope, board),
    enabled: !isSchedule && !!board && eventType === "card.moved",
  });
  const destinations = readable(columns) ?? [];
  const usageOptions = attachmentUsageOptions(scope);
  const usage = useQuery({ ...usageOptions, enabled: isSchedule });
  const [rejectedAt, setRejectedAt] = useState<number>();
  const intervalQuota =
    action.error instanceof QuotaError &&
    isScheduleIntervalQuota(action.error.quota)
      ? action.error.quota
      : undefined;
  const reportedMinimum = readable(usage)?.min_schedule_interval_seconds;
  const minInterval =
    intervalQuota &&
    (rejectedAt === usage.dataUpdatedAt || reportedMinimum == null)
      ? intervalQuota.limit
      : reportedMinimum;
  const refresh = () => refreshWorkspace(scope, "automation");
  return (
    <Dialog
      open
      close={close}
      title={t(
        isSchedule
          ? entry
            ? "automation.editSchedule"
            : "automation.createSchedule"
          : entry
            ? "automation.editTrigger"
            : "automation.createTrigger",
      )}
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
                  card_id: keepsCard ? cardId : null,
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
              if (
                error instanceof QuotaError &&
                isScheduleIntervalQuota(error.quota)
              ) {
                setRejectedAt(usage.dataUpdatedAt);
                void usage.refetch();
              }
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
          <div className="stack automation-fields">
            <SettingRow label={t("common.name")}>
              <Input
                name="name"
                controlSize="md"
                required
                maxLength={128}
                defaultValue={entry?.name ?? ""}
              />
            </SettingRow>
            <SettingRow label={t("scheduleDialog.boardScope")}>
              <Combobox
                value={board}
                disabled={action.pending}
                onValueChange={(next) => {
                  setBoardOverride(next === anchorBoard ? undefined : next);
                  setToColumnId("");
                }}
              >
                <Option value="">
                  {t(
                    keepsCard && !anchorBoard
                      ? "scheduleDialog.cardOnly"
                      : "scheduleDialog.wholeWorkspace",
                  )}
                </Option>
                {board && !readable(boards)?.some(({ id }) => id === board) && (
                  <Option value={board}>
                    {t("scheduleDialog.currentBoard")}
                  </Option>
                )}
                {readable(boards)?.map((item) => (
                  <Option value={item.id} key={item.id}>
                    {item.name}
                  </Option>
                ))}
              </Combobox>
            </SettingRow>
            {cardId &&
              (keepsCard ? (
                <SettingRow label={t("nav.card")}>
                  <span>
                    {card
                      ? `#${card.card_number} ${card.title}`
                      : cardId.slice(0, 8)}
                  </span>
                </SettingRow>
              ) : (
                <small className="callout" role="status">
                  {t("scheduleDialog.clearCardWarning")}
                </small>
              ))}
            {isSchedule ? (
              <>
                <TimingPicker
                  prior={priorSchedule?.timing}
                  disabled={action.pending}
                  mode={timing}
                  setMode={setTiming}
                  timezone={timezone.trim()}
                  org={scope.org}
                  minInterval={minInterval}
                  manageUrl={
                    intervalQuota?.manage_url ?? readable(usage)?.manage_url
                  }
                  usageKey={usageOptions.queryKey}
                />
                <SettingRow label={t("scheduleDialog.timezone")}>
                  <Input
                    name="timezone"
                    controlSize="md"
                    required
                    value={timezone}
                    onChange={({ currentTarget }) =>
                      setTimezone(currentTarget.value)
                    }
                  />
                </SettingRow>
                <details className="product-settings">
                  <summary>{t("automation.advanced")}</summary>
                  <SettingRow label={t("scheduleDialog.failureLimit")}>
                    <NumberStepper
                      name="failure"
                      label={t("scheduleDialog.failureLimit")}
                      min={1}
                      required
                      value={failureLimit}
                      onChange={setFailureLimit}
                      disabled={action.pending}
                    />
                  </SettingRow>
                </details>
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
            <SettingRow
              label={
                isSchedule
                  ? t("scheduleDialog.prompt")
                  : t("cloud.instructions")
              }
            >
              <Textarea
                name="instructions"
                required
                rows={3}
                defaultValue={
                  priorSchedule?.prompt ?? priorTrigger?.instructions ?? ""
                }
              />
            </SettingRow>
          </div>
          <TargetOrder
            agents={agents}
            agentsReady={agentsReady}
            ids={targetIds}
            set={setTargetIds}
            disabled={action.pending}
          />
        </fieldset>
        {draft.conflicted && latest && draft.revision !== undefined && (
          <EditConflict
            revision={draft.revision}
            latestRevision={latest.revision}
            acceptLatest={() => {
              if ("timing" in latest) setAcceptedSchedule(latest);
              draft.acceptLatest();
            }}
            refresh={refresh}
          >
            <dl className="collab-facts">
              <dt>{t("common.name")}</dt>
              <dd>{latest.name}</dd>
              <dt>{t("scheduleDialog.boardScope")}</dt>
              <dd>
                {latest.board_id
                  ? (readable(boards)?.find(({ id }) => id === latest.board_id)
                      ?.name ?? latest.board_id)
                  : t(
                      latestCardId
                        ? "scheduleDialog.cardOnly"
                        : "scheduleDialog.wholeWorkspace",
                    )}
              </dd>
              {latestCardId && (
                <>
                  <dt>{t("nav.card")}</dt>
                  <dd>
                    {latestCard
                      ? `#${latestCard.card_number} ${latestCard.title}`
                      : latestCardId.slice(0, 8)}
                  </dd>
                </>
              )}
              <dt>{t("automationEntry.targetOrder")}</dt>
              <dd>
                {latest.target_agent_ids
                  .map((id) => agentLabel(agents, id))
                  .join(", ")}
              </dd>
              {"timing" in latest ? (
                <>
                  <dt>{t("scheduleDialog.timing")}</dt>
                  <dd>
                    {schedulePreview(latest.timing, latest.timezone, locale)}
                  </dd>
                  <dt>{t("scheduleDialog.failureLimit")}</dt>
                  <dd>{latest.failure_limit}</dd>
                  <dt>{t("scheduleDialog.prompt")}</dt>
                  <dd>{latest.prompt}</dd>
                </>
              ) : (
                <>
                  <dt>{t("scheduleDialog.event")}</dt>
                  <dd>{codeLabel(t, latest.event_type)}</dd>
                  {latest.event_type === "card.moved" && (
                    <>
                      <dt>{t("scheduleDialog.destinationColumn")}</dt>
                      <dd>
                        {latest.to_column_id
                          ? (destinations.find(
                              ({ id }) => id === latest.to_column_id,
                            )?.name ?? latest.to_column_id)
                          : t("boardToolbar.anyColumn")}
                      </dd>
                    </>
                  )}
                  <dt>{t("cloud.instructions")}</dt>
                  <dd>{latest.instructions}</dd>
                </>
              )}
            </dl>
          </EditConflict>
        )}
        <ErrorState
          error={
            (intervalQuota && timing === "interval"
              ? undefined
              : action.error) ??
            boards.error ??
            columns.error
          }
          quotaOrg={scope.org}
          quotaRefreshKeys={[usageOptions.queryKey]}
        />
        <FormActions>
          <Button
            type="submit"
            variant="primary"
            disabled={locked || !targetIds.length}
          >
            {entry
              ? t("common.save")
              : isSchedule
                ? t("automation.createSchedule")
                : t("automation.createEventTrigger")}
          </Button>
        </FormActions>
      </form>
    </Dialog>
  );
}

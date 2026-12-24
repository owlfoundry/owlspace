import { LabelManager } from "../../components/LabelManager";
import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { api, required, type Schema } from "../../api/session";
import {
  boardApi,
  categories,
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import {
  checkRevision,
  patchBoard,
  type Board,
  type Card,
  type Column,
} from "../../api/boards";
import {
  GuardThreshold,
  guardDraftValue,
  parseGuardDraft,
} from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  ErrorState,
  Field,
  Input,
  SettingRow,
  SettingsCard,
  SegmentedControl,
  NumberStepper,
  Select,
  Option,
  ToggleSwitch,
} from "../../components/ui";
import { SettingsForm } from "../../components/ui/SettingsForm";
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
  const { t } = useLocale();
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
      <fieldset className="operation-fieldset stack" disabled={action.pending}>
        <Field label={t("board.columnName")}>
          <Input autoFocus name="name" required maxLength={128} />
        </Field>
        <Field label={t("board.category")}>
          <Select name="category" disabled={action.pending}>
            {categories.map((category) => (
              <Option key={category} value={category}>
                {codeLabel(t, category)}
              </Option>
            ))}
          </Select>
        </Field>
      </fieldset>
      <ErrorState error={action.error} />
      <Button type="submit" variant="primary" disabled={action.pending}>
        {t("board.createColumn")}
      </Button>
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
  const { t } = useLocale();
  return (
    <SettingsForm
      className="column-settings"
      fields={{
        name: column.name,
        order: String(column.position),
        default: column.is_default_for_category ? "yes" : "no",
      }}
      fence={`${board.revision}:${column.revision}`}
      label={t("board.saveColumn")}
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
      {(values, set, locked) => (
        <>
          <span className="muted">
            {codeLabel(t, column.category)}
            {column.is_default_for_category ? t("boardSettings.default") : ""}
          </span>
          <Field label={t("common.name")}>
            <Input
              value={values.name}
              onChange={(e) => set("name", e.currentTarget.value)}
              required
              maxLength={128}
            />
          </Field>
          <Field label={t("common.order")}>
            <Input
              type="number"
              min={0}
              value={values.order}
              onChange={(e) => set("order", e.currentTarget.value)}
              required
            />
          </Field>
          <label className="product-check">
            <ToggleSwitch
              checked={
                column.is_default_for_category || values.default === "yes"
              }
              disabled={locked || column.is_default_for_category}
              onChange={(e) =>
                set("default", e.currentTarget.checked ? "yes" : "no")
              }
            />{" "}
            {t("boardSettings.defaultForCategory")}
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
  const { t } = useLocale();
  const action = useAction();
  const needTarget = column.is_default_for_category || cards.length > 0;
  if (needTarget && !alternatives.length) return null;
  return (
    <details className="product-settings">
      <summary>
        {t("boardSettings.retire")} {column.name}
      </summary>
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
        <fieldset
          className="operation-fieldset stack"
          disabled={action.pending}
        >
          {needTarget ? (
            <p className="muted">
              {t("board.moveRemaining", {
                count: cards.length,
                category: codeLabel(t, column.category),
              })}
            </p>
          ) : (
            <p className="muted">{t("boardSettings.thisColumnIsEmpty")}</p>
          )}
          {needTarget && (
            <Field label={t("boardSettings.moveCardsTo")}>
              <Select name="destination" required disabled={action.pending}>
                <Option value="">{t("board.chooseColumn")}</Option>
                {alternatives.map(({ id, name }) => (
                  <Option key={id} value={id}>
                    {name}
                  </Option>
                ))}
              </Select>
            </Field>
          )}
        </fieldset>
        <ErrorState error={action.error} />
        <Button type="submit" variant="danger" disabled={action.pending}>
          {t("boardSettings.confirmRetirement")}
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
  const { t } = useLocale();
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
  const days = readable(policy)?.days;
  const override = board.auto_archive_completed_days_override;
  const effective = override ?? days;
  return (
    <div className="product-form">
      <SettingsCard
        title={t("limits.automatic")}
        detail={t("boardSettings.controlAutomaticAgentWakeupsOnThisBoard")}
      >
        <SettingsForm
          fields={{
            warning: guardDraftValue(board.loop_guard_warning_override),
            hard_stop: guardDraftValue(board.loop_guard_hard_stop_override),
          }}
          fence={board.revision}
          className="settings-rows"
          label={t("boardSettings.saveBoardAutomaticRunLimits")}
          disabled={!canWrite}
          refresh={refresh}
          commit={(values) =>
            save({
              loop_guard_warning_override: parseGuardDraft(values.warning),
              loop_guard_hard_stop_override: parseGuardDraft(values.hard_stop),
            })
          }
        >
          {(values, set, locked) => (
            <>
              <GuardThreshold
                name="warning"
                label={t("limits.warning")}
                effective={board.effective_loop_guard?.warning}
                draft={{
                  value: values.warning,
                  change: (value) => set("warning", value),
                }}
                disabled={locked}
              />
              <GuardThreshold
                name="hard_stop"
                label={t("limits.hardStop")}
                effective={board.effective_loop_guard?.hard_stop}
                draft={{
                  value: values.hard_stop,
                  change: (value) => set("hard_stop", value),
                }}
                disabled={locked}
              />
            </>
          )}
        </SettingsForm>
      </SettingsCard>
      <SettingsCard title={t("boardSettings.workAndAttention")}>
        {canWrite ? (
          <SettingsForm
            fields={{
              name: board.name,
              attention: board.assigned_agent_attention ?? "only_mention",
            }}
            fence={board.revision}
            className="settings-rows"
            label={t("board.settingsSave")}
            refresh={refresh}
            commit={(values) =>
              save({
                name: values.name,
                assigned_agent_attention:
                  values.attention === "all" ? "all" : "only_mention",
              })
            }
          >
            {(values, set, locked) => (
              <>
                <SettingRow label={t("board.name")}>
                  <Input
                    value={values.name}
                    onChange={(e) => set("name", e.currentTarget.value)}
                    required
                    maxLength={128}
                  />
                </SettingRow>
                <SettingRow label={t("boardSettings.assignedAgentAttention")}>
                  <Select
                    value={values.attention}
                    disabled={locked}
                    onValueChange={(nextValue) => set("attention", nextValue)}
                  >
                    <Option value="only_mention">
                      {t("boardSettings.mentionsOnly")}
                    </Option>
                    <Option value="all">
                      {t("boardSettings.allEligibleUpdates")}
                    </Option>
                  </Select>
                </SettingRow>
              </>
            )}
          </SettingsForm>
        ) : (
          <SettingRow label={t("boardSettings.assignedAgentAttention")}>
            {board.assigned_agent_attention === "all"
              ? t("boardSettings.allEligibleUpdates")
              : t("boardSettings.mentionsOnly")}
          </SettingRow>
        )}
      </SettingsCard>
      <LabelManager scope={scope} canWrite={canWrite} />
      {board.effective_loop_guard && (
        <details className="product-settings">
          <summary>{t("boardSettings.agentWakeupLimits")}</summary>
          <p className="muted">
            {(["warning", "hard_stop"] as const)
              .map((limit) => {
                const threshold = board.effective_loop_guard?.[limit];
                return threshold
                  ? `${codeLabel(t, limit)}: ${threshold.value === 0 ? t("loopGuard.off") : threshold.value} (${t(`guard.source.${threshold.source}`)})`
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
              label={t("boardSettings.saveWakeupLimits")}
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
                  <Field label={t("boardSettings.warning0OffBlankInherits")}>
                    <Input
                      type="number"
                      min={0}
                      value={values.warning}
                      onChange={(e) => set("warning", e.currentTarget.value)}
                    />
                  </Field>
                  <Field label={t("boardSettings.hardStop0OffBlankInherits")}>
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
      <SettingsCard
        title={t("boardSettings.terminalAutoArchive")}
        detail={t("boardSettings.appliesToDoneAndCancelled")}
      >
        <SettingRow
          label={t("boardSettings.effectiveInterval")}
          hint={t("board.archiveSummary", {
            workspace:
              days === undefined
                ? t("files.unavailable")
                : days === null
                  ? t("loopGuard.off")
                  : t("board.archiveDays", { count: days }),
            board:
              override == null
                ? t("loopGuard.inherit")
                : override === 0
                  ? t("loopGuard.off")
                  : t("board.archiveDays", { count: override }),
          })}
        >
          {effective === undefined
            ? t("files.unavailable")
            : !effective
              ? t("loopGuard.off")
              : t("board.archiveDays", { count: effective })}
        </SettingRow>
        {canManage && (
          <>
            <SettingsForm
              className="settings-rows"
              fields={{ days: String(days ?? "") }}
              fence={days ?? null}
              disabled={days === undefined}
              label={t("boardSettings.saveWorkspaceInterval")}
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
                <SettingRow
                  label={t("boardSettings.workspaceDays")}
                  hint={t("boardSettings.leaveBlankToTurnOff")}
                >
                  <Input
                    type="number"
                    min={1}
                    value={values.days}
                    onChange={(e) => set("days", e.currentTarget.value)}
                  />
                </SettingRow>
              )}
            </SettingsForm>
            <SettingsForm
              className="settings-rows"
              fields={{ days: String(override ?? "") }}
              fence={board.revision}
              label={t("boardSettings.saveBoardInterval")}
              refresh={refresh}
              commit={(values) =>
                save({
                  auto_archive_completed_days_override: optionalNumber(
                    values.days,
                  ),
                })
              }
            >
              {(values, set, locked) => (
                <SettingRow label={t("boardSettings.boardInterval")}>
                  <div className="stack">
                    <SegmentedControl
                      label={t("boardSettings.boardArchiveInterval")}
                      disabled={locked}
                      value={
                        values.days === ""
                          ? "inherit"
                          : values.days === "0"
                            ? "off"
                            : "custom"
                      }
                      options={[
                        { value: "inherit", label: t("loopGuard.inherit") },
                        { value: "off", label: t("loopGuard.off") },
                        { value: "custom", label: t("loopGuard.custom") },
                      ]}
                      onChange={(mode) =>
                        set(
                          "days",
                          mode === "inherit"
                            ? ""
                            : mode === "off"
                              ? "0"
                              : String(effective || 30),
                        )
                      }
                    />
                    {values.days !== "" && values.days !== "0" && (
                      <NumberStepper
                        label={t("boardSettings.days")}
                        value={values.days}
                        min={1}
                        required
                        disabled={locked}
                        onChange={(value) => set("days", value)}
                      />
                    )}
                  </div>
                </SettingRow>
              )}
            </SettingsForm>
          </>
        )}
        <ErrorState error={policy.error} />
      </SettingsCard>
      <details className="product-settings">
        <summary>{t("boardSettings.boardProject")}</summary>
        <ProjectPicker
          scope={scope}
          label={t("boardSettings.boardProject")}
          emptyLabel={t("boardSettings.inheritWorkspaceDefault")}
          selection={board.project_id ?? null}
          canSelect={canWrite}
          canManageProjects={canWrite}
          onSelect={async (id) => {
            try {
              await patchBoard(scope, board, { project_id: id });
            } finally {
              await refresh();
            }
          }}
        />
      </details>
      <details className="product-settings">
        <summary>{t("board.columns")}</summary>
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
              {column.name} · {codeLabel(t, column.category)}
            </p>
          ),
        )}
      </details>
    </div>
  );
}

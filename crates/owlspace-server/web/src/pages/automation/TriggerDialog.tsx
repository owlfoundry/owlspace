import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import type { Column } from "../../api/boards";
import { Combobox, Select, SettingRow, StatusIcon } from "../../components/ui";
import { events } from "./model";

const descriptions = {
  "card.created": "automation.describeCreated",
  "card.moved": "automation.describeMoved",
  "card.commented": "automation.describeComment",
  "card.comment_updated": "automation.describeCommentEdit",
  "card.comment_deleted": "automation.describeCommentDelete",
  "card.ready_unassigned": "automation.describeUnassigned",
  "card.prerequisite_reopened": "automation.describeReopened",
} as const;

export function TriggerFields({
  eventType,
  toColumnId,
  board,
  destinations,
  loading,
  disabled,
  setEventType,
  setToColumnId,
}: {
  eventType: string;
  toColumnId: string;
  board: string;
  destinations: Column[];
  loading: boolean;
  disabled: boolean;
  setEventType: (_event: string) => void;
  setToColumnId: (_id: string) => void;
}) {
  const { t } = useLocale();
  return (
    <>
      <SettingRow label={t("scheduleDialog.event")}>
        <Select
          value={eventType}
          disabled={disabled}
          onValueChange={(next) => {
            setEventType(next);
            setToColumnId("");
          }}
          options={[
            ...(eventType && !events.some((event) => event === eventType)
              ? [{ value: eventType, label: eventType }]
              : []),
            ...events.map((value) => ({
              value,
              label: codeLabel(t, value),
              description: t(descriptions[value]),
              keywords: value,
            })),
          ]}
        />
      </SettingRow>
      {!!board && eventType === "card.moved" && (
        <SettingRow
          label={t("scheduleDialog.destinationColumn")}
          hint={t("triggerDialog.runForAnyDestinationOrOneSpecific")}
        >
          <Combobox
            value={toColumnId}
            disabled={disabled}
            onValueChange={setToColumnId}
            options={[
              { value: "", label: t("boardToolbar.anyColumn") },
              ...(toColumnId &&
              !destinations.some(({ id }) => id === toColumnId)
                ? [
                    {
                      value: toColumnId,
                      label: loading
                        ? t("automation.currentColumnLoading")
                        : t("automation.currentColumn"),
                    },
                  ]
                : []),
              ...destinations.map((column) => ({
                value: column.id,
                label: column.name,
                icon: <StatusIcon kind={column.category} />,
              })),
            ]}
          />
        </SettingRow>
      )}
    </>
  );
}

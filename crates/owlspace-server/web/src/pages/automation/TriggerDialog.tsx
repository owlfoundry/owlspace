import type { Column } from "../../api/boards";
import { Combobox, Select, SettingRow, StatusIcon } from "../../components/ui";
import { events } from "./model";

const descriptions = {
  "card.created": ["Card created", "A new Card is added to a Board."],
  "card.moved": ["Card moved", "A Card enters a different column."],
  "card.commented": ["Comment added", "A comment is posted on a Card."],
  "card.comment_updated": [
    "Comment edited",
    "An existing Card comment changes.",
  ],
  "card.comment_deleted": ["Comment deleted", "A Card comment is removed."],
  "card.ready_unassigned": [
    "Ready Card without an Agent",
    "A Card becomes ready without an execution Agent.",
  ],
  "card.prerequisite_reopened": [
    "Prerequisite reopened",
    "A completed dependency is reopened.",
  ],
} satisfies Record<(typeof events)[number], [string, string]>;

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
  return (
    <>
      <SettingRow label="Event">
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
              label: descriptions[value][0],
              description: descriptions[value][1],
              keywords: value,
            })),
          ]}
        />
      </SettingRow>
      {!!board && eventType === "card.moved" && (
        <SettingRow
          label="Destination column"
          hint="Run for any destination or one specific column."
        >
          <Combobox
            value={toColumnId}
            disabled={disabled}
            onValueChange={setToColumnId}
            options={[
              { value: "", label: "Any column" },
              ...(toColumnId &&
              !destinations.some(({ id }) => id === toColumnId)
                ? [
                    {
                      value: toColumnId,
                      label: loading
                        ? "Loading current column…"
                        : "Current column",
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

import { useState } from "react";
import { titleCase } from "../../api/workspace";
import { Button, MultiSelect, SettingRow } from "../../components/ui";

function eventLabel(event: string) {
  return event.split(".").map(titleCase).join(" · ");
}

export function EventPicker({
  catalog,
  initial,
  disabled,
}: {
  catalog: string[];
  initial: string[];
  disabled: boolean;
}) {
  const [selected, setSelected] = useState(() =>
    catalog.filter((item) => initial.includes(item)),
  );
  const options = [...catalog].sort().map((value) => ({
    value,
    label: eventLabel(value),
    description: value,
    keywords: value,
    group: titleCase(value.split(".")[0] ?? "Events"),
  }));
  return (
    <SettingRow
      label="Subscribed events"
      hint="Select the changes your receiver needs."
    >
      <div className="stack event-picker">
        {selected.map((value) => (
          <input key={value} type="hidden" name="event" value={value} />
        ))}
        <MultiSelect
          placeholder="Choose events"
          disabled={disabled}
          options={options}
          values={selected}
          onValuesChange={setSelected}
        />
        <div className="row">
          <Button
            size="sm"
            variant="quiet"
            disabled={
              disabled || !catalog.length || selected.length === catalog.length
            }
            onClick={() => setSelected([...catalog])}
          >
            Select all
          </Button>
          <Button
            size="sm"
            variant="quiet"
            disabled={disabled || !selected.length}
            onClick={() => setSelected([])}
          >
            Clear
          </Button>
        </div>
      </div>
    </SettingRow>
  );
}

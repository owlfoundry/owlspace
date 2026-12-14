import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { useState } from "react";
import { Button, MultiSelect, SettingRow } from "../../components/ui";

export function EventPicker({
  catalog,
  initial,
  disabled,
}: {
  catalog: string[];
  initial: string[];
  disabled: boolean;
}) {
  const { t } = useLocale();
  const [selected, setSelected] = useState(() =>
    catalog.filter((item) => initial.includes(item)),
  );
  const options = [...catalog].sort().map((value) => ({
    value,
    label: codeLabel(t, value),
    description: value,
    keywords: value,
    group: t("notice.card"),
  }));
  return (
    <SettingRow
      label={t("eventPicker.subscribedEvents")}
      hint={t("eventPicker.selectTheChangesYourReceiverNeeds")}
    >
      <div className="stack event-picker">
        {selected.map((value) => (
          <input key={value} type="hidden" name="event" value={value} />
        ))}
        <MultiSelect
          placeholder={t("eventPicker.chooseEvents")}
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
            {t("eventPicker.selectAll")}
          </Button>
          <Button
            size="sm"
            variant="quiet"
            disabled={disabled || !selected.length}
            onClick={() => setSelected([])}
          >
            {t("eventPicker.clear")}
          </Button>
        </div>
      </div>
    </SettingRow>
  );
}

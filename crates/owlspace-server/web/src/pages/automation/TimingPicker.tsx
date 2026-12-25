import { useLocale } from "../../i18n/provider";
import { useState } from "react";
import {
  DatePicker,
  Input,
  NumberStepper,
  SegmentedControl,
  Select,
  SettingRow,
} from "../../components/ui";
import { schedulePreview, timingPresets, type Timing } from "./timing";

export function TimingPicker({
  prior,
  mode,
  setMode,
  disabled,
  timezone,
}: {
  prior: Timing | undefined;
  mode: Timing["kind"];
  disabled: boolean;
  timezone: string;
  setMode: (_mode: Timing["kind"]) => void;
}) {
  const { locale, t } = useLocale();
  const [interval, setInterval] = useState(
    String(prior?.kind === "interval" ? prior.interval_seconds : 3600),
  );
  const [cron, setCron] = useState(
    prior?.kind === "cron" ? prior.cron_expr : "0 9 * * 1-5",
  );
  const [once, setOnce] = useState(
    prior?.kind === "once"
      ? new Date(prior.once_at).toISOString().slice(0, 16)
      : "",
  );
  const preview = schedulePreview(
    mode === "interval"
      ? { kind: mode, interval_seconds: Number(interval) }
      : mode === "cron"
        ? { kind: mode, cron_expr: cron }
        : { kind: mode, once_at: once ? `${once}Z` : "" },
    timezone,
    locale,
  );
  return (
    <>
      <SettingRow
        label={t("scheduleDialog.timing")}
        hint={t("timingPicker.chooseATimingModeOrStartFrom")}
      >
        <div className="stack timing-mode">
          <SegmentedControl
            value={mode}
            disabled={disabled}
            onChange={setMode}
            options={[
              { value: "interval", label: t("timing.intervalMode") },
              { value: "cron", label: t("timing.cronMode") },
              { value: "once", label: t("timing.onceMode") },
            ]}
          />
          <Select
            aria-label={t("timingPicker.timingPresets")}
            placeholder={t("timingPicker.timingPresets")}
            controlSize="md"
            value={
              timingPresets.find(
                (preset) =>
                  mode === preset.mode &&
                  (mode === "interval" ? interval : cron) === preset.value,
              )?.label ?? ""
            }
            options={timingPresets.map((preset) => ({
              value: preset.label,
              label: t(preset.label),
            }))}
            disabled={disabled}
            onValueChange={(value) => {
              const preset = timingPresets.find(({ label }) => label === value);
              if (!preset) return;
              setMode(preset.mode);
              if (preset.mode === "interval") setInterval(preset.value);
              else setCron(preset.value);
            }}
          />
        </div>
      </SettingRow>
      {mode === "interval" && (
        <SettingRow label={t("timingPicker.intervalSeconds")}>
          <NumberStepper
            name="interval"
            disabled={disabled}
            label={t("timingPicker.intervalSeconds2")}
            min={1}
            value={interval}
            required
            onChange={setInterval}
          />
        </SettingRow>
      )}
      {mode === "cron" && (
        <SettingRow
          label={t("timingPicker.cronExpression")}
          hint={t("timingPicker.minuteHourDayMonthWeekday")}
        >
          <Input
            name="cron"
            required
            value={cron}
            onChange={({ currentTarget }) => setCron(currentTarget.value)}
            spellCheck={false}
          />
        </SettingRow>
      )}
      {mode === "once" && (
        <SettingRow label={t("timingPicker.runAtUtc")}>
          <DatePicker
            name="once"
            withTime
            utc
            required
            disabled={disabled}
            value={once}
            onValueChange={setOnce}
          />
        </SettingRow>
      )}
      {preview && (
        <SettingRow label={t("timing.preview")}>
          <output className="meta">{preview}</output>
        </SettingRow>
      )}
    </>
  );
}

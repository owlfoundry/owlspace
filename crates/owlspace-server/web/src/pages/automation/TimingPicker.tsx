import { useState } from "react";
import {
  Button,
  Input,
  NumberStepper,
  SegmentedControl,
  SettingRow,
} from "../../components/ui";
import { timingPresets, type Timing } from "./timing";

export function TimingPicker({
  prior,
  mode,
  setMode,
  disabled,
}: {
  prior: Timing | undefined;
  mode: Timing["kind"];
  disabled: boolean;
  setMode: (_mode: Timing["kind"]) => void;
}) {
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
  return (
    <>
      <SettingRow
        label="Timing"
        hint="Choose a timing mode or start from a preset."
      >
        <div className="stack timing-mode">
          <SegmentedControl
            value={mode}
            disabled={disabled}
            onChange={setMode}
            options={[
              { value: "interval", label: "Interval" },
              { value: "cron", label: "Cron" },
              { value: "once", label: "One-time" },
            ]}
          />
          <div className="row" role="group" aria-label="Timing presets">
            {timingPresets.map((preset) => (
              <Button
                key={preset.label}
                size="sm"
                className="preset-chip"
                disabled={disabled}
                aria-pressed={
                  mode === preset.mode &&
                  (mode === "interval" ? interval : cron) === preset.value
                }
                onClick={() => {
                  setMode(preset.mode);
                  if (preset.mode === "interval") setInterval(preset.value);
                  else setCron(preset.value);
                }}
              >
                {preset.label}
              </Button>
            ))}
          </div>
        </div>
      </SettingRow>
      {mode === "interval" && (
        <SettingRow label="Interval seconds">
          <NumberStepper
            name="interval"
            disabled={disabled}
            label="interval seconds"
            min={1}
            value={interval}
            required
            onChange={setInterval}
          />
        </SettingRow>
      )}
      {mode === "cron" && (
        <SettingRow
          label="Cron expression"
          hint="Minute, hour, day, month, weekday."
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
        <SettingRow label="Run at (UTC)">
          <Input
            name="once"
            type="datetime-local"
            required
            value={once}
            onChange={({ currentTarget }) => setOnce(currentTarget.value)}
          />
        </SettingRow>
      )}
    </>
  );
}

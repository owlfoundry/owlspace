import { useLocale } from "../../i18n/provider";
import { useRef, useState } from "react";
import type { QueryKey } from "@tanstack/react-query";
import type { Schema } from "../../api/session";
import {
  OrganizationLimitAction,
  scheduleIntervalLabel,
} from "../../components/ui/Surface";
import {
  Button,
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
  org,
  minInterval,
  intervalQuota,
  manageUrl,
  usageKey,
}: {
  prior: Timing | undefined;
  mode: Timing["kind"];
  disabled: boolean;
  timezone: string;
  org: string;
  minInterval?: number | undefined;
  intervalQuota?:
    Pick<Schema<"QuotaExceeded">, "current" | "manage_url"> | undefined;
  manageUrl?: string | null | undefined;
  usageKey: QueryKey;
  setMode: (_mode: Timing["kind"]) => void;
}) {
  const { locale, t } = useLocale();
  const intervalInput = useRef<HTMLInputElement>(null);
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
  const requestedInterval = Number(interval);
  const intervalTooShort =
    minInterval != null &&
    requestedInterval > 0 &&
    requestedInterval < minInterval;
  const preferredManageUrl =
    intervalQuota &&
    (intervalQuota.current == null ||
      requestedInterval === intervalQuota.current)
      ? intervalQuota.manage_url
      : undefined;
  const minimum = intervalTooShort
    ? scheduleIntervalLabel(minInterval, locale)
    : undefined;
  const preview = schedulePreview(
    mode === "interval"
      ? { kind: mode, interval_seconds: requestedInterval }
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
            inputRef={intervalInput}
            name="interval"
            disabled={disabled}
            label={t("timingPicker.intervalSeconds2")}
            min={1}
            value={interval}
            required
            onChange={setInterval}
          />
          {minimum && (
            <div className="notice stack" role="status">
              <span>{t("limits.minimumInterval", { interval: minimum })}</span>
              <div className="row collab-wrap">
                <Button
                  size="sm"
                  disabled={disabled}
                  onClick={() => {
                    setInterval(String(minInterval));
                    intervalInput.current?.focus();
                  }}
                >
                  {t("limits.setMinimumInterval", { interval: minimum })}
                </Button>
                <OrganizationLimitAction
                  org={org}
                  context="schedule_interval"
                  preferredManageUrl={preferredManageUrl}
                  manageUrl={manageUrl}
                  refreshKeys={[usageKey]}
                />
              </div>
            </div>
          )}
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

import type { Schema } from "../../api/session";

export type Timing = Schema<"ScheduleTiming">;
export const timingPresets = [
  { label: "Every 15m", mode: "interval", value: "900" },
  { label: "Hourly", mode: "interval", value: "3600" },
  { label: "Daily 09:00", mode: "cron", value: "0 9 * * *" },
  { label: "Weekdays 09:00", mode: "cron", value: "0 9 * * 1-5" },
] as const;

export function scheduleTiming(mode: Timing["kind"], raw: string): Timing {
  switch (mode) {
    case "interval":
      return { kind: mode, interval_seconds: Number(raw) };
    case "cron":
      return { kind: mode, cron_expr: raw };
    case "once":
      return { kind: mode, once_at: new Date(`${raw}Z`).toISOString() };
  }
}

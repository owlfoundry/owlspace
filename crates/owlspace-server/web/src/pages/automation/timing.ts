import { formatDate, type Locale } from "../../i18n/locale.ts";
import { translator } from "../../i18n/translate.ts";
import type { Schema } from "../../api/session";

export type Timing = Schema<"ScheduleTiming">;
export const timingPresets = [
  { label: "timing.preset15", mode: "interval", value: "900" },
  { label: "timing.hourly", mode: "interval", value: "3600" },
  { label: "timing.presetDaily", mode: "cron", value: "0 9 * * *" },
  { label: "timing.presetWeekday", mode: "cron", value: "0 9 * * 1-5" },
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

/** Describe common POSIX cron patterns without guessing the meaning of other expressions. */
export function schedulePreview(
  timing: Timing,
  zone: string,
  locale: Locale,
): string | null {
  const t = translator(locale);
  switch (timing.kind) {
    case "interval": {
      const seconds = timing.interval_seconds;
      if (!Number.isSafeInteger(seconds) || seconds <= 0) return null;
      if (seconds === 3600) return t("timing.hourly");
      if (seconds === 60) return t("timing.oneMinute");
      if (seconds === 1) return t("timing.oneSecond");
      if (seconds % 3600 === 0)
        return t("timing.everyHour", { count: seconds / 3600 });
      if (seconds % 60 === 0)
        return t("timing.everyMinute", { count: seconds / 60 });
      return t("timing.everySecond", { count: seconds });
    }
    case "once":
      return Number.isFinite(Date.parse(timing.once_at))
        ? t("timing.once", {
            time: formatDate(locale, timing.once_at, {
              timeZone: "UTC",
              dateStyle: "medium",
              timeStyle: "short",
            }),
          })
        : null;
    case "cron": {
      const expression = timing.cron_expr.trim();
      if (!expression || !zone.trim()) return null;
      const match =
        /^(\d{1,2})\s+(\d{1,2})\s+\*\s+\*\s+(\*|1-5|mon-fri)$/i.exec(
          expression,
        );
      if (!match || Number(match[1]) > 59 || Number(match[2]) > 23)
        return t("timing.cron", { expression, zone });
      const time = `${match[2]!.padStart(2, "0")}:${match[1]!.padStart(2, "0")}`;
      return t(match[3] === "*" ? "timing.daily" : "timing.weekdays", {
        time,
        zone,
      });
    }
  }
}

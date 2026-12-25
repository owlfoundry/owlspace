// Treat a calendar day as a UTC midnight so DST cannot move it during navigation.
export const dayKey = (day: Date) => day.toISOString().slice(0, 10);

export function addDays(day: Date, count: number) {
  const next = new Date(day);
  next.setUTCDate(next.getUTCDate() + count);
  return next;
}

export function firstDayOfMonth(day: Date) {
  const first = new Date(day);
  first.setUTCDate(1);
  return first;
}

export function addMonths(day: Date, count: number) {
  const first = firstDayOfMonth(day);
  first.setUTCMonth(first.getUTCMonth() + count);
  const following = new Date(first);
  following.setUTCMonth(following.getUTCMonth() + 1);
  const last = addDays(following, -1).getUTCDate();
  return addDays(first, Math.min(last, day.getUTCDate()) - 1);
}

export const weekdayIndex = (day: Date, weekStartsOn: number) =>
  (day.getUTCDay() - weekStartsOn + 7) % 7;

export function calendarDays(day: Date, weekStartsOn: number) {
  const first = firstDayOfMonth(day);
  const offset = weekdayIndex(first, weekStartsOn);
  return Array.from({ length: 42 }, (_, index) =>
    addDays(first, index - offset),
  );
}

export function wallDateTime(now: Date, utc: boolean) {
  if (utc) return now.toISOString().slice(0, 16);
  return new Date(now.getTime() - now.getTimezoneOffset() * 60_000)
    .toISOString()
    .slice(0, 16);
}

export function timeValue(hour: string, minute: string) {
  const part = (text: string, limit: number) =>
    /^\d{1,2}$/.test(text) && Number(text) < limit;
  return part(hour, 24) && part(minute, 60)
    ? `${hour.padStart(2, "0")}:${minute.padStart(2, "0")}`
    : null;
}

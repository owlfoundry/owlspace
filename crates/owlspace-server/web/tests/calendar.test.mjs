import assert from "node:assert/strict";
import process from "node:process";
import test from "node:test";
import {
  addDays,
  addMonths,
  calendarDays,
  dayKey,
  timeValue,
  wallDateTime,
} from "../src/components/ui/calendar.ts";

const date = (key) => new Date(`${key}T00:00Z`);

test("calendar weeks align to the locale's first weekday and span month edges", () => {
  const day = date("2028-02-29");
  assert.deepEqual(calendarDays(day, 0).slice(0, 7).map(dayKey), [
    "2028-01-30",
    "2028-01-31",
    "2028-02-01",
    "2028-02-02",
    "2028-02-03",
    "2028-02-04",
    "2028-02-05",
  ]);
  assert.equal(dayKey(calendarDays(day, 1)[0]), "2028-01-31");
});

test("calendar navigation clamps month ends and crosses DST-free day boundaries", () => {
  assert.equal(dayKey(addMonths(date("2028-01-31"), 1)), "2028-02-29");
  assert.equal(dayKey(addMonths(date("2028-02-29"), 12)), "2029-02-28");
  assert.equal(dayKey(addMonths(date("2028-01-31"), -1)), "2027-12-31");
  assert.equal(dayKey(addDays(date("2028-03-12"), 1)), "2028-03-13");
});

test("time segments normalize to 24-hour wall time and reject incomplete edits", () => {
  assert.equal(timeValue("0", "5"), "00:05");
  assert.equal(timeValue("23", "59"), "23:59");
  for (const [hour, minute] of [
    ["24", "00"],
    ["00", "60"],
    ["1", ""],
    ["-1", "10"],
  ]) {
    assert.equal(timeValue(hour, minute), null);
  }
});

test("Automation uses UTC while credential defaults use browser wall time", () => {
  const previous = process.env.TZ;
  process.env.TZ = "America/Los_Angeles";
  try {
    const now = new Date("2028-03-12T01:30:00Z");
    assert.equal(wallDateTime(now, true), "2028-03-12T01:30");
    assert.equal(wallDateTime(now, false), "2028-03-11T17:30");
  } finally {
    if (previous === undefined) delete process.env.TZ;
    else process.env.TZ = previous;
  }
});

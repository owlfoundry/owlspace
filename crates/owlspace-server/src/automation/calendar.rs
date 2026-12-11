//! Calendar evaluation in UTC with the bundled IANA database.

use std::sync::LazyLock;

use croner::{
    Cron,
    parser::{CronParser, Seconds, Year},
};
use jiff::{
    SignedDuration, Timestamp,
    tz::{AmbiguousOffset, TimeZone, TimeZoneDatabase},
};
use serde::Serialize;
use time::{Duration, OffsetDateTime, UtcOffset};

static TZDB: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);
const MICROS_PER_SECOND: i128 = 1_000_000;
const NO_NEXT: CalendarError = CalendarError("no representable next schedule occurrence");

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CalendarError(pub &'static str);

type Result<T> = std::result::Result<T, CalendarError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Timing {
    Once { once_at: OffsetDateTime },
    Interval { interval_seconds: i64 },
    Cron { cron_expr: String },
}

#[derive(Debug, Clone)]
pub struct Calendar(Clock);

#[derive(Debug, Clone)]
enum Clock {
    Once(OffsetDateTime),
    Interval(i64),
    Cron { pattern: Box<Cron>, zone: TimeZone },
}

/// Normalize a timestamp to the exact precision and offset persisted in PostgreSQL.
#[must_use]
pub(crate) fn utc_micros(value: OffsetDateTime) -> OffsetDateTime {
    value
        .to_offset(UtcOffset::UTC)
        .replace_nanosecond(value.nanosecond() / 1_000 * 1_000)
        .expect("truncating nanoseconds preserves the valid range")
}

impl Calendar {
    /// Validate the timing, named timezone, and interval floor.
    ///
    /// # Errors
    /// Rejects invalid schedules and intervals below policy.
    pub fn new(timing: &Timing, timezone: &str, floor: u64) -> Result<Self> {
        let zone = TZDB
            .get(timezone)
            .map_err(|_| CalendarError("invalid IANA timezone"))?;
        match timing {
            Timing::Once { once_at } if once_at.offset() == UtcOffset::UTC => {
                Ok(Self(Clock::Once(utc_micros(*once_at))))
            }
            Timing::Once { .. } => Err(CalendarError("once_at must be UTC")),
            Timing::Interval { interval_seconds } if *interval_seconds <= 0 => {
                Err(CalendarError("interval_seconds must be positive"))
            }
            Timing::Interval { interval_seconds } if interval_seconds.unsigned_abs() < floor => {
                Err(CalendarError("interval_seconds is below policy minimum"))
            }
            Timing::Interval { interval_seconds } => Ok(Self(Clock::Interval(*interval_seconds))),
            Timing::Cron { cron_expr } => Ok(Self(Clock::Cron {
                pattern: Box::new(parse_cron(cron_expr)?),
                zone,
            })),
        }
    }

    /// Calculate a new deadline for create/update/resume, reanchoring intervals at `now`.
    ///
    /// # Errors
    /// Rejects an unrepresentable deadline.
    pub fn next_on_enable(&self, now: OffsetDateTime) -> Result<OffsetDateTime> {
        let now = utc_micros(now);
        match &self.0 {
            Clock::Once(at) => Ok((*at).max(now)),
            Clock::Interval(seconds) => interval_after(now, *seconds, now),
            Clock::Cron { pattern, zone } => cron_after(pattern, zone, now, None, 0),
        }
    }

    /// Advance after deciding a due occurrence. The caller keeps `last_slot` as the run's
    /// scheduled time; this operation skips directly over missed slots.
    ///
    /// # Errors
    /// Rejects an unrepresentable deadline or missing interval origin.
    pub fn next_after_due(
        &self,
        now: OffsetDateTime,
        last_slot: OffsetDateTime,
        origin: Option<OffsetDateTime>,
        floor: u64,
    ) -> Result<Option<OffsetDateTime>> {
        let now = utc_micros(now).max(utc_micros(last_slot));
        match &self.0 {
            Clock::Once(_) => Ok(None),
            Clock::Interval(seconds) => interval_after(
                origin.ok_or(NO_NEXT)?,
                *seconds,
                after_floor(now, last_slot, floor)?,
            )
            .map(Some),
            Clock::Cron { pattern, zone } => {
                cron_after(pattern, zone, now, Some(last_slot), floor).map(Some)
            }
        }
    }
}

fn parse_cron(expression: &str) -> Result<Cron> {
    const INVALID: CalendarError = CalendarError("expected a five-field POSIX cron expression");
    let mut fields = expression.split_ascii_whitespace();
    for names in [
        "",
        "",
        "",
        "JAN FEB MAR APR MAY JUN JUL AUG SEP OCT NOV DEC",
        "SUN MON TUE WED THU FRI SAT",
    ] {
        let field = fields.next().ok_or(INVALID)?;
        for token in field
            .split(['*', ',', '-', '/'])
            .filter(|part| !part.is_empty())
        {
            if !(token.bytes().all(|b| b.is_ascii_digit())
                || names
                    .split_ascii_whitespace()
                    .any(|name| token.eq_ignore_ascii_case(name)))
            {
                return Err(INVALID);
            }
        }
    }
    if fields.next().is_some() {
        return Err(INVALID);
    }
    CronParser::builder()
        .seconds(Seconds::Disallowed)
        .year(Year::Disallowed)
        .build()
        .parse(expression)
        .map_err(|_| INVALID)
}

fn interval_after(
    origin: OffsetDateTime,
    seconds: i64,
    now: OffsetDateTime,
) -> Result<OffsetDateTime> {
    let origin = utc_micros(origin).unix_timestamp_nanos() / 1_000;
    let now = now.unix_timestamp_nanos() / 1_000;
    let period = i128::from(seconds) * MICROS_PER_SECOND;
    let slot = if now < origin {
        0
    } else {
        (now - origin) / period + 1
    };
    OffsetDateTime::from_unix_timestamp_nanos((origin + slot * period) * 1_000).map_err(|_| NO_NEXT)
}

// Convert the inclusive floor to an exclusive lower bound without shifting the slots.
fn after_floor(
    now: OffsetDateTime,
    last_slot: OffsetDateTime,
    floor: u64,
) -> Result<OffsetDateTime> {
    let floor = i64::try_from(floor).map_err(|_| NO_NEXT)?;
    let threshold = utc_micros(last_slot)
        .checked_add(Duration::seconds(floor))
        .and_then(|at| at.checked_sub(Duration::microseconds(1)))
        .ok_or(NO_NEXT)?;
    Ok(now.max(threshold))
}

fn cron_after(
    pattern: &Cron,
    zone: &TimeZone,
    now: OffsetDateTime,
    last_slot: Option<OffsetDateTime>,
    floor: u64,
) -> Result<OffsetDateTime> {
    let after = last_slot.map_or(Ok(now), |slot| after_floor(now, slot, floor))?;
    let after = Timestamp::from_nanosecond(after.unix_timestamp_nanos()).map_err(|_| NO_NEXT)?;
    let local = zone.to_datetime(after);
    // Evaluate cron against civil time. Croner's fixed-time policies distinguish wildcard
    // jobs; OwlSpace applies the same gap/fold rule to every POSIX expression.
    let mut cursor = local;
    loop {
        let due = pattern
            .find_next_occurrence(&cursor, true)
            .map_err(|_| NO_NEXT)?;
        let ambiguous = zone.to_ambiguous_timestamp(due);
        let earlier = ambiguous.earlier().map_err(|_| NO_NEXT)?;
        let instant = if matches!(ambiguous.offset(), AmbiguousOffset::Gap { .. }) {
            zone.following(earlier).next().ok_or(NO_NEXT)?.timestamp()
        } else {
            earlier
        };
        if instant > after {
            return OffsetDateTime::from_unix_timestamp_nanos(instant.as_nanosecond())
                .map_err(|_| NO_NEXT);
        }
        // Around a fold a civil match can map to an already-elapsed instant. Advance the
        // cron cursor, not the UTC timeline; the second copy of the slot never fires.
        cursor = due
            .checked_add(SignedDuration::from_secs(1))
            .map_err(|_| NO_NEXT)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::format_description::well_known::Rfc3339;

    fn timestamp(value: &str) -> OffsetDateTime {
        OffsetDateTime::parse(value, &Rfc3339).unwrap()
    }

    fn cron(expression: &str, zone: &str) -> Calendar {
        Calendar::new(
            &Timing::Cron {
                cron_expr: expression.to_owned(),
            },
            zone,
            0,
        )
        .unwrap()
    }

    #[test]
    fn accepts_only_five_standard_fields_and_named_time_zones() {
        for valid in ["0 1 * JAN MON-FRI", "*/5 0-23 * * 0,7", "0 1 13 * MON"] {
            assert!(parse_cron(valid).is_ok(), "{valid}");
        }
        for invalid in [
            "0 0 * *",
            "0 0 0 * * *",
            "0 0 * * * 2026",
            "@daily",
            "0 0 L * *",
            "0 0 * * MON#2",
            "0 0 ? * *",
            "0 0 * * MONL",
            "60 * * * *",
        ] {
            assert!(parse_cron(invalid).is_err(), "{invalid}");
        }
        for zone in ["America/Fake", "+04:00", "EST5EDT,M3.2.0,M11.1.0"] {
            assert!(
                Calendar::new(
                    &Timing::Interval {
                        interval_seconds: 1
                    },
                    zone,
                    0
                )
                .is_err()
            );
        }
    }

    #[test]
    fn gap_coalesces_at_transition_and_fold_uses_first_copy() {
        for expression in ["30 2 * * *", "30 2-2 * * *", "30 1-2/1 * * *"] {
            let calendar = cron(expression, "America/New_York");
            assert_eq!(
                calendar
                    .next_on_enable(timestamp("2026-03-08T07:00:00Z") - Duration::microseconds(1))
                    .unwrap(),
                timestamp("2026-03-08T07:00:00Z")
            );
        }
        let calendar = cron("30 1 * * *", "America/New_York");
        assert_eq!(
            calendar
                .next_on_enable(timestamp("2026-11-01T05:00:00Z"))
                .unwrap(),
            timestamp("2026-11-01T05:30:00Z")
        );
        assert_eq!(
            calendar
                .next_on_enable(timestamp("2026-11-01T06:15:00Z"))
                .unwrap(),
            timestamp("2026-11-02T06:30:00Z")
        );
    }

    #[test]
    fn interval_coalesces_from_original_utc_slots() {
        let origin = timestamp("2026-01-01T00:00:00.123456Z");
        let timing = Timing::Interval {
            interval_seconds: 60,
        };
        assert!(Calendar::new(&timing, "UTC", 61).is_err());
        let calendar = Calendar::new(&timing, "UTC", 60).unwrap();
        let missed = origin + Duration::days(30);
        assert_eq!(
            calendar
                .next_after_due(missed, origin, Some(origin), 60)
                .unwrap(),
            Some(missed + Duration::minutes(1))
        );
        assert_eq!(
            calendar.next_on_enable(missed).unwrap(),
            missed + Duration::minutes(1)
        );
    }

    #[test]
    fn cron_floor_skips_real_slots_and_accepts_exact_threshold() {
        let calendar = cron("* * * * *", "UTC");
        let last = timestamp("2026-01-01T00:00:00Z");
        for (floor, minutes) in [(60, 1), (61, 2), (120, 2), (121, 3)] {
            assert_eq!(
                calendar.next_after_due(last, last, None, floor).unwrap(),
                Some(last + Duration::minutes(minutes))
            );
        }
        let now = last + Duration::days(20);
        assert_eq!(
            calendar.next_after_due(now, last, None, 60).unwrap(),
            Some(now + Duration::minutes(1))
        );
    }

    #[test]
    fn once_is_utc_and_coalesces_only_before_consumption() {
        let at = timestamp("2026-01-01T00:00:00.123456999Z");
        let timing = Timing::Once { once_at: at };
        let calendar = Calendar::new(&timing, "UTC", 60).unwrap();
        assert_eq!(
            calendar.next_on_enable(at - Duration::MINUTE).unwrap(),
            utc_micros(at)
        );
        let later = at + Duration::MINUTE;
        assert_eq!(calendar.next_on_enable(later).unwrap(), utc_micros(later));
        assert_eq!(calendar.next_after_due(later, at, None, 0).unwrap(), None);
        assert!(
            Calendar::new(
                &Timing::Once {
                    once_at: timestamp("2026-01-01T01:00:00+01:00")
                },
                "UTC",
                0
            )
            .is_err()
        );
    }
}

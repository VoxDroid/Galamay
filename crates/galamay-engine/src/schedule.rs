//! Scheduled messages (section 12): what the user saves, and when one is due.
//!
//! Everything here is plain arithmetic over a time zone and the time of day;
//! the engine's harness decides what may be sent. Only the user makes or
//! changes a schedule, in the desktop app: no tool, no message of the
//! extension and nothing of the control server can list, make or change one.

use galamay_protocol::wire::ChatLabel;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// Most schedules.
pub const MAX_SCHEDULES: usize = 20;
/// Most characters of a schedule's name.
pub const MAX_SCHEDULE_NAME_CHARS: usize = 64;
/// Most characters of a schedule's message. The line Galamay puts before it
/// goes into the same message, which holds 8,000.
pub const MAX_SCHEDULE_TEXT_CHARS: usize = 7_800;
/// How long a message that is due waits for its chat before it counts as
/// missed.
pub(crate) const WAIT_MS: i64 = 15 * 60 * 1000;
/// Failures or misses in a row that pause a schedule.
pub(crate) const MAX_FAILURES: u8 = 3;

/// How far ahead of the clock a time already dealt with may lie before the
/// clock is taken to have been wrong then. More than any time zone or
/// summer time moves it.
const CLOCK_WAS_WRONG_MS: i64 = 26 * 3600 * 1000;
const HOUR_MS: i64 = 3600 * 1000;

/// When a schedule sends. All times are the computer's local time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum When {
    /// Once, at `at`: `YYYY-MM-DDTHH:MM`.
    Once {
        /// The date and time.
        at: String,
    },
    /// On each of `days` (1 is Monday, 7 is Sunday; all seven is every day)
    /// at `time`: `HH:MM`.
    Days {
        /// The weekdays, each once.
        days: Vec<u8>,
        /// The time of day.
        time: String,
    },
    /// Every `hours` hours (1 to 24), the first that long after it was saved.
    Hours {
        /// The hours between two messages.
        hours: u8,
    },
}

/// A schedule as the desktop app saves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleDraft {
    /// The schedule to change; `None` for a new one.
    #[serde(default)]
    pub id: Option<String>,
    /// The user's name for it.
    pub name: String,
    /// The message. Exactly one of this and `prompt`.
    #[serde(default)]
    pub text: Option<String>,
    /// The name of a saved prompt, read when the message is sent.
    #[serde(default)]
    pub prompt: Option<String>,
    /// The chat's site.
    pub site: String,
    /// The chat.
    pub chat: String,
    /// When to send.
    pub when: When,
}

/// How the last occurrence of a schedule ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    /// The message was sent.
    Sent,
    /// It could not be sent in time, or may not be sent now; nothing was
    /// sent.
    Missed,
    /// Sending was tried and failed, or its outcome is not known.
    Failed,
}

/// The last thing a schedule did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRun {
    /// When, in milliseconds since 1970.
    pub at: i64,
    /// The outcome.
    pub result: RunResult,
    /// Why, when there is more to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A schedule as the desktop app lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduleInfo {
    /// Its id, such as `s3`.
    pub id: String,
    /// The user's name for it.
    pub name: String,
    /// The message, when it has its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The saved prompt it sends otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The chat: site and title.
    pub chat: ChatLabel,
    /// Whether a tab shows that chat now.
    pub chat_open: bool,
    /// When it sends.
    pub when: When,
    /// Whether it is paused: by the user, or after three failures or misses
    /// in a row.
    pub paused: bool,
    /// Failures and misses in a row.
    pub failures: u8,
    /// The next time, in milliseconds since 1970; none while paused and for a
    /// one-time message that has had its time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// Why a message that is due has not gone yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
    /// The last outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<LastRun>,
}

/// How far a schedule has got.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Progress {
    /// Nothing before this is sent: when it was saved or let go on.
    pub since: i64,
    /// The local date and time of the last time dealt with (`days`), so a
    /// time that comes twice runs once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled: Option<String>,
    /// The next time (`hours`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// A one-time message has had its time.
    #[serde(default)]
    pub done: bool,
}

/// A time that has come and is not dealt with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Due {
    /// When it was, in milliseconds since 1970.
    pub at: i64,
    /// The local date and time, for `days`.
    pub local: Option<DateTime>,
}

fn parse_time(s: &str) -> Option<Time> {
    if s.len() != 5 || s.as_bytes().get(2) != Some(&b':') {
        return None;
    }
    s.parse().ok()
}

fn parse_at(s: &str) -> Option<DateTime> {
    if s.len() != 16 || s.as_bytes().get(10) != Some(&b'T') {
        return None;
    }
    s.parse().ok()
}

fn at_text(dt: DateTime) -> String {
    dt.strftime("%Y-%m-%dT%H:%M").to_string()
}

/// The instant of a local date and time. One that does not exist (the clock
/// goes forward over it) is the next minute that does; one that comes twice
/// is the first of the two.
pub(crate) fn instant_of(dt: DateTime, zone: &TimeZone) -> Option<i64> {
    let mut dt = dt;
    // A zone has skipped at most a whole day.
    for _ in 0..=26 * 60 {
        let found = zone.to_ambiguous_zoned(dt);
        if matches!(found.offset(), AmbiguousOffset::Gap { .. }) {
            // The last minute of the calendar stays itself.
            dt = dt.saturating_add(SignedDuration::from_secs(60));
            continue;
        }
        return Some(found.earlier().ok()?.timestamp().as_millisecond());
    }
    None
}

fn local_date(ms: i64, zone: &TimeZone) -> Option<Date> {
    Some(
        Timestamp::from_millisecond(ms)
            .ok()?
            .to_zoned(zone.clone())
            .date(),
    )
}

impl When {
    /// The rules of a time, apart from whether it has passed.
    pub(crate) fn check(&self) -> Result<(), String> {
        match self {
            When::Once { at } => parse_at(at)
                .map(|_| ())
                .ok_or_else(|| "the date and time are not complete".into()),
            When::Days { days, time } => {
                if parse_time(time).is_none() {
                    return Err("the time of day is not complete".into());
                }
                let mut seen = [false; 7];
                for d in days {
                    let slot = usize::from(d.wrapping_sub(1));
                    if seen.get(slot).is_none_or(|s| *s) {
                        return Err("the days are not days of the week, each once".into());
                    }
                    seen[slot] = true;
                }
                if days.is_empty() {
                    return Err("choose at least one day".into());
                }
                Ok(())
            }
            When::Hours { hours } => {
                if (1..=24).contains(hours) {
                    Ok(())
                } else {
                    Err("the hours must be from 1 to 24".into())
                }
            }
        }
    }

    /// Where a schedule saved or let go on at `now` starts.
    pub(crate) fn start(&self, now: i64) -> Progress {
        Progress {
            since: now,
            handled: None,
            next: match self {
                When::Hours { hours } => Some(now.saturating_add(i64::from(*hours) * HOUR_MS)),
                _ => None,
            },
            done: false,
        }
    }

    /// Corrects what a change of the computer's clock made wrong, so a
    /// schedule does not wait for a time that is now far off. Whether
    /// something changed.
    pub(crate) fn follow_clock(&self, p: &mut Progress, zone: &TimeZone, now: i64) -> bool {
        let before = p.clone();
        // A minute or so is how a clock is set right.
        if p.since > now.saturating_add(60_000) {
            p.since = now;
        }
        match self {
            When::Once { .. } => {}
            When::Days { .. } => {
                let ahead = p
                    .handled
                    .as_deref()
                    .and_then(parse_at)
                    .and_then(|dt| instant_of(dt, zone))
                    .is_some_and(|at| at > now.saturating_add(CLOCK_WAS_WRONG_MS));
                if ahead {
                    p.handled = None;
                }
            }
            When::Hours { hours } => {
                let latest = now.saturating_add(i64::from(*hours) * HOUR_MS);
                // A time too far back to count from is no time at all.
                if p.next
                    .is_none_or(|n| n > latest || now.checked_sub(n).is_none())
                {
                    p.next = Some(latest);
                }
            }
        }
        *p != before
    }

    /// The latest time that has come and is not dealt with. Earlier ones are
    /// dropped: missed times never pile up.
    pub(crate) fn due(&self, p: &Progress, zone: &TimeZone, now: i64) -> Option<Due> {
        match self {
            When::Once { at } => {
                if p.done {
                    return None;
                }
                let at = instant_of(parse_at(at)?, zone)?;
                (at <= now).then_some(Due { at, local: None })
            }
            When::Days { days, time } => {
                let time = parse_time(time)?;
                let mut date = local_date(now, zone)?.tomorrow().ok()?;
                let handled = p.handled.as_deref().and_then(parse_at);
                for _ in 0..10 {
                    if days.contains(&weekday(date)) {
                        let dt = date.to_datetime(time);
                        let at = instant_of(dt, zone)?;
                        if at <= now {
                            let new = at >= p.since && handled.is_none_or(|h| dt > h);
                            return new.then_some(Due {
                                at,
                                local: Some(dt),
                            });
                        }
                    }
                    date = date.yesterday().ok()?;
                }
                None
            }
            When::Hours { hours } => {
                let next = p.next?;
                if next > now {
                    return None;
                }
                let step = i64::from(*hours) * HOUR_MS;
                // Back from now by what is left over a whole number of
                // steps since `next`, which cannot pass either end.
                let at = now - now.checked_sub(next)?.checked_rem(step)?;
                Some(Due { at, local: None })
            }
        }
    }

    /// Notes that `due` is dealt with.
    pub(crate) fn dealt_with(&self, p: &mut Progress, due: Due) {
        match self {
            When::Once { .. } => p.done = true,
            When::Days { .. } => p.handled = due.local.map(at_text),
            When::Hours { hours } => {
                p.next = Some(due.at.saturating_add(i64::from(*hours) * HOUR_MS));
            }
        }
    }

    /// The next time after `now`, for the app to show.
    pub(crate) fn next_after(&self, p: &Progress, zone: &TimeZone, now: i64) -> Option<i64> {
        match self {
            When::Once { at } => {
                if p.done {
                    return None;
                }
                instant_of(parse_at(at)?, zone)
            }
            When::Days { days, time } => {
                let time = parse_time(time)?;
                let mut date = local_date(now, zone)?;
                let handled = p.handled.as_deref().and_then(parse_at);
                for _ in 0..16 {
                    if days.contains(&weekday(date)) {
                        let dt = date.to_datetime(time);
                        let at = instant_of(dt, zone)?;
                        if at > now && handled.is_none_or(|h| dt > h) {
                            return Some(at);
                        }
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
            When::Hours { .. } => p.next,
        }
    }
}

/// 1 for Monday to 7 for Sunday.
fn weekday(date: Date) -> u8 {
    date.weekday().to_monday_one_offset().unsigned_abs()
}

/// The rules of a name and a message.
pub(crate) fn check_words(name: &str, text: Option<&str>) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("give it a name".into());
    }
    if name.chars().count() > MAX_SCHEDULE_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(format!(
            "the name is one line of at most {MAX_SCHEDULE_NAME_CHARS} characters"
        ));
    }
    let Some(text) = text else {
        return Ok(());
    };
    if text.trim().is_empty() {
        return Err("the message is empty".into());
    }
    if text.chars().count() > MAX_SCHEDULE_TEXT_CHARS {
        return Err(format!(
            "the message is longer than {MAX_SCHEDULE_TEXT_CHARS} characters"
        ));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("the message holds a character that cannot be typed".into());
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn times_from_a_file_overflow_nothing() {
        let zone = TimeZone::UTC;
        let now = 1_800_000_000_000;
        let when = When::Hours { hours: 1 };
        for far in [i64::MIN, i64::MAX] {
            let mut p = Progress {
                since: far,
                next: Some(far),
                ..Progress::default()
            };
            let due = when.due(&p, &zone, now);
            if let Some(due) = due {
                when.dealt_with(&mut p, due);
            }
            when.follow_clock(&mut p, &zone, now);
        }
        // Zero hours are refused, and must not divide by zero either.
        let zero = When::Hours { hours: 0 };
        assert!(zero.check().is_err());
        let p = Progress {
            next: Some(0),
            ..Progress::default()
        };
        assert_eq!(zero.due(&p, &zone, now), None);
    }

    fn berlin() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    /// A local time of Berlin in milliseconds.
    fn at(s: &str) -> i64 {
        instant_of(parse_at(s).unwrap(), &berlin()).unwrap()
    }

    fn daily(time: &str) -> When {
        When::Days {
            days: (1..=7).collect(),
            time: time.into(),
        }
    }

    /// Deals with what is due at `now` and says when it was.
    fn take(w: &When, p: &mut Progress, now: i64) -> Option<i64> {
        let due = w.due(p, &berlin(), now)?;
        w.dealt_with(p, due);
        Some(due.at)
    }

    #[test]
    fn times_that_cannot_be_are_refused() {
        for bad in [
            When::Once {
                at: "2027-02-30T10:00".into(),
            },
            When::Once {
                at: "2027-02-01".into(),
            },
            daily("25:00"),
            daily("9:00"),
            When::Days {
                days: vec![],
                time: "09:00".into(),
            },
            When::Days {
                days: vec![1, 1],
                time: "09:00".into(),
            },
            When::Days {
                days: vec![8],
                time: "09:00".into(),
            },
            When::Days {
                days: vec![0],
                time: "09:00".into(),
            },
            When::Hours { hours: 0 },
            When::Hours { hours: 25 },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        daily("00:00").check().unwrap();
        When::Hours { hours: 24 }.check().unwrap();
    }

    #[test]
    fn a_day_schedule_runs_once_on_its_days_only() {
        // 2027-01-04 is a Monday.
        let w = When::Days {
            days: vec![1, 3],
            time: "09:00".into(),
        };
        let mut p = w.start(at("2027-01-04T08:00"));
        assert_eq!(take(&w, &mut p, at("2027-01-04T08:59")), None);
        assert_eq!(
            take(&w, &mut p, at("2027-01-04T09:00")),
            Some(at("2027-01-04T09:00"))
        );
        assert_eq!(take(&w, &mut p, at("2027-01-04T09:10")), None);
        assert_eq!(take(&w, &mut p, at("2027-01-05T09:10")), None);
        assert_eq!(
            w.next_after(&p, &berlin(), at("2027-01-05T09:10")),
            Some(at("2027-01-06T09:00"))
        );
        assert_eq!(
            take(&w, &mut p, at("2027-01-06T09:00")),
            Some(at("2027-01-06T09:00"))
        );
    }

    #[test]
    fn saved_after_its_time_it_waits_for_the_next() {
        let w = daily("09:00");
        let mut p = w.start(at("2027-01-04T09:01"));
        assert_eq!(take(&w, &mut p, at("2027-01-04T09:05")), None);
        assert_eq!(
            take(&w, &mut p, at("2027-01-05T09:00")),
            Some(at("2027-01-05T09:00"))
        );
    }

    #[test]
    fn missed_times_do_not_pile_up() {
        let w = daily("09:00");
        let mut p = w.start(at("2027-01-01T10:00"));
        // Three weeks without a look: one time, the latest.
        assert_eq!(
            take(&w, &mut p, at("2027-01-22T12:00")),
            Some(at("2027-01-22T09:00"))
        );
        assert_eq!(take(&w, &mut p, at("2027-01-22T12:00")), None);
        let w = When::Hours { hours: 2 };
        let mut p = w.start(at("2027-01-01T10:00"));
        assert_eq!(
            take(&w, &mut p, at("2027-01-01T19:30")),
            Some(at("2027-01-01T18:00"))
        );
        assert_eq!(p.next, Some(at("2027-01-01T20:00")));
    }

    #[test]
    fn a_time_the_clock_skips_runs_at_the_next_minute_that_exists() {
        // In Berlin 02:00 to 03:00 does not exist on 2027-03-28.
        assert_eq!(at("2027-03-28T02:30"), at("2027-03-28T03:00"));
        let w = daily("02:30");
        let mut p = w.start(at("2027-03-27T03:00"));
        assert_eq!(take(&w, &mut p, at("2027-03-28T01:59")), None);
        assert_eq!(
            take(&w, &mut p, at("2027-03-28T03:00")),
            Some(at("2027-03-28T03:00"))
        );
        assert_eq!(take(&w, &mut p, at("2027-03-28T03:01")), None);
        assert_eq!(
            take(&w, &mut p, at("2027-03-29T02:30")),
            Some(at("2027-03-29T02:30"))
        );
    }

    #[test]
    fn a_time_that_comes_twice_runs_once() {
        // In Berlin 02:00 to 03:00 comes twice on 2027-10-31.
        let w = daily("02:30");
        let mut p = w.start(at("2027-10-30T12:00"));
        let first = at("2027-10-31T02:30");
        assert_eq!(take(&w, &mut p, first), Some(first));
        // An hour later the clock says 02:30 again.
        assert_eq!(take(&w, &mut p, first + HOUR_MS), None);
        assert_eq!(
            w.next_after(&p, &berlin(), first + HOUR_MS),
            Some(at("2027-11-01T02:30"))
        );
    }

    #[test]
    fn a_clock_set_back_runs_nothing_twice_and_one_set_far_back_is_followed() {
        let w = daily("09:00");
        let zone = berlin();
        let mut p = w.start(at("2027-01-04T08:00"));
        take(&w, &mut p, at("2027-01-04T09:00")).unwrap();
        // Set back by an hour: the same time of the same day is not run again.
        w.follow_clock(&mut p, &zone, at("2027-01-04T08:30"));
        assert_eq!(take(&w, &mut p, at("2027-01-04T09:00")), None);
        // The clock was a month ahead by mistake; set right, it goes on.
        take(&w, &mut p, at("2027-02-04T09:00")).unwrap();
        assert!(w.follow_clock(&mut p, &zone, at("2027-01-05T08:00")));
        assert_eq!(
            take(&w, &mut p, at("2027-01-05T09:00")),
            Some(at("2027-01-05T09:00"))
        );
        let w = When::Hours { hours: 1 };
        let mut p = w.start(at("2027-02-04T09:00"));
        w.follow_clock(&mut p, &zone, at("2027-01-04T09:00"));
        assert_eq!(p.next, Some(at("2027-01-04T10:00")));
    }

    #[test]
    fn a_one_time_message_has_one_time() {
        let w = When::Once {
            at: "2027-01-04T09:00".into(),
        };
        let mut p = w.start(at("2027-01-01T00:00"));
        assert_eq!(take(&w, &mut p, at("2027-01-04T08:59")), None);
        assert!(take(&w, &mut p, at("2027-01-09T00:00")).is_some());
        assert_eq!(take(&w, &mut p, at("2027-01-09T00:00")), None);
        assert_eq!(w.next_after(&p, &berlin(), at("2027-01-09T00:00")), None);
    }

    #[test]
    fn names_and_messages_keep_to_their_limits() {
        check_words("morning", Some("Run the tests.\nThen tell me.")).unwrap();
        check_words("morning", None).unwrap();
        let long = "x".repeat(MAX_SCHEDULE_TEXT_CHARS + 1);
        for (name, text) in [
            (" ", "x"),
            ("a\nb", "x"),
            ("a", " \n"),
            ("a", "x\u{1b}y"),
            ("a", long.as_str()),
        ] {
            assert!(check_words(name, Some(text)).is_err(), "{name:?}");
        }
    }
}

#[cfg(test)]
mod rest_tests;

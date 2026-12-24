//! Times that cannot be read or counted, at the ends of the calendar.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn once(at: &str) -> When {
    When::Once { at: at.into() }
}

fn daily(time: &str) -> When {
    When::Days {
        days: vec![1, 2, 3, 4, 5, 6, 7],
        time: time.into(),
    }
}

/// A moment past the last one the calendar holds.
const BEYOND: i64 = i64::MAX;

#[test]
fn a_time_or_date_written_wrongly_is_not_complete() {
    assert!(daily("09x00").check().is_err());
    assert!(once("2026-01-01 09:00").check().is_err());
}

#[test]
fn a_schedule_whose_stored_time_is_damaged_never_runs() {
    let zone = TimeZone::UTC;
    let p = Progress::default();
    for when in [once("damaged"), daily("damaged")] {
        assert_eq!(when.due(&p, &zone, 0), None);
    }
    assert_eq!(once("damaged").next_after(&p, &zone, 0), None);
    assert_eq!(daily("damaged").next_after(&p, &zone, 0), None);
}

#[test]
fn a_clock_beyond_the_calendar_makes_nothing_due() {
    let zone = TimeZone::UTC;
    let p = Progress::default();
    assert_eq!(daily("09:00").due(&p, &zone, BEYOND), None);
    assert_eq!(daily("09:00").next_after(&p, &zone, BEYOND), None);
    // The last day of the calendar has no next one.
    let last = Timestamp::MAX.as_millisecond();
    assert_eq!(daily("23:59").due(&p, &zone, last), None);
    assert_eq!(daily("00:00").next_after(&p, &zone, last), None);
    // Its evening is past the last moment there is.
    assert_eq!(once("9999-12-31T23:59").due(&p, &zone, 0), None);
    assert_eq!(once("9999-12-31T23:59").next_after(&p, &zone, 0), None);
    let hours = When::Hours { hours: 1 };
    let far = Progress {
        next: Some(i64::MIN),
        ..Progress::default()
    };
    assert_eq!(hours.due(&far, &zone, 1), None);
}

#[test]
fn a_time_already_dealt_with_is_not_due_again() {
    let zone = TimeZone::UTC;
    let p = Progress {
        handled: Some("2030-01-01T09:00".into()),
        ..Progress::default()
    };
    // 2026-01-05 12:00 UTC.
    assert_eq!(daily("09:00").due(&p, &zone, 1_767_614_400_000), None);
}

#[test]
fn a_name_longer_than_a_line_allows_is_refused() {
    let long = "a".repeat(MAX_SCHEDULE_NAME_CHARS + 1);
    assert!(check_words(&long, None).is_err());
}

#[test]
fn a_calendar_that_runs_out_gives_no_next_time() {
    let p = Progress::default();
    let ahead = TimeZone::fixed(jiff::tz::Offset::constant(14));
    let utc = TimeZone::UTC;
    let end = Timestamp::MAX.as_millisecond();
    // No tomorrow.
    assert_eq!(daily("00:00").due(&p, &ahead, end), None);
    assert_eq!(daily("00:00").next_after(&p, &ahead, end), None);
    // Tomorrow, or later today, is past the last moment.
    let late = end - 12 * 60 * 60 * 1000;
    assert_eq!(daily("23:59").due(&p, &utc, late), None);
    assert_eq!(daily("23:59").next_after(&p, &utc, late), None);
    // No yesterday.
    let none = When::Days {
        days: Vec::new(),
        time: "00:00".into(),
    };
    assert_eq!(none.due(&p, &utc, Timestamp::MIN.as_millisecond()), None);
    assert_eq!(When::Hours { hours: 1 }.due(&p, &utc, 0), None);
}

#[test]
fn a_day_already_dealt_with_is_not_shown_as_next() {
    let p = Progress {
        handled: Some("2099-01-01T09:00".into()),
        ..Progress::default()
    };
    assert_eq!(
        daily("09:00").next_after(&p, &TimeZone::UTC, 1_767_614_400_000),
        None
    );
}

/// A zone made to skip two whole days has no instant for a time in the gap.
#[test]
fn a_time_in_a_gap_longer_than_a_day_is_no_time() {
    let zone = TimeZone::posix("AAA24BBB-24,J100/2,J200/2").unwrap();
    let inside: DateTime = "2026-04-10T03:00".parse().unwrap();
    assert_eq!(instant_of(inside, &zone), None);
    assert_eq!(
        once("2026-04-10T03:00").next_after(&Progress::default(), &zone, 0),
        None
    );
}

#[test]
fn a_schedule_without_a_day_has_no_time() {
    let never = When::Days {
        days: Vec::new(),
        time: "09:00".into(),
    };
    let zone = TimeZone::UTC;
    let p = Progress::default();
    assert_eq!(never.due(&p, &zone, 1_800_000_000_000), None);
    assert_eq!(never.next_after(&p, &zone, 1_800_000_000_000), None);
}

/// On the last day of the calendar there is no next one.
#[test]
fn the_end_of_the_calendar_gives_no_time() {
    let zone = TimeZone::fixed(jiff::tz::Offset::constant(25));
    let now = Timestamp::MAX.as_second() * 1_000;
    assert_eq!(local_date(now, &zone), Some(jiff::civil::Date::MAX));
    let p = Progress::default();
    assert_eq!(daily("09:00").due(&p, &zone, now), None);
    let weekday_before = When::Days {
        days: vec![weekday(jiff::civil::Date::MAX) % 7 + 1],
        time: "09:00".into(),
    };
    assert_eq!(weekday_before.next_after(&p, &zone, now), None);
}

#[test]
fn the_last_time_of_every_so_many_hours_is_counted_from_its_start() {
    let zone = TimeZone::UTC;
    let every = When::Hours { hours: 3 };
    let p = Progress {
        next: Some(1_000),
        ..Progress::default()
    };
    for (now, at) in [
        (1_000, 1_000),
        (1_000 + 3 * HOUR_MS - 1, 1_000),
        (1_000 + 3 * HOUR_MS, 1_000 + 3 * HOUR_MS),
        (1_000 + 8 * HOUR_MS, 1_000 + 6 * HOUR_MS),
    ] {
        assert_eq!(every.due(&p, &zone, now).map(|d| d.at), Some(at), "{now}");
    }
    let never = When::Hours { hours: 0 };
    assert_eq!(never.due(&p, &zone, 2_000), None);
}

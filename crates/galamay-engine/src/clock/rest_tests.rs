//! The computer's clock and time zone, a zone without a name, and hands moving a test clock at once.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn the_computers_clock_starts_near_nothing_and_knows_its_zone() {
    let clock = SystemClock::default();
    assert!(clock.now() < Duration::from_secs(5));
    assert_eq!(clock.time_zone(), TimeZone::system());
}

#[test]
fn a_time_zone_nobody_has_is_not_taken() {
    let clock = ManualClock::default();
    let before = clock.time_zone();
    assert!(!clock.set_time_zone("Nowhere/Town"));
    assert_eq!(clock.time_zone(), before);
}

#[test]
fn a_test_clock_loses_no_step_when_moved_from_two_places() {
    let clock = ManualClock::default();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for _ in 0..20_000 {
                    clock.advance(Duration::from_nanos(1));
                }
            });
        }
    });
    assert_eq!(clock.now(), Duration::from_nanos(160_000));
}

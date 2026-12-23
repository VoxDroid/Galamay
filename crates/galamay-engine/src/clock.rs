//! Injectable time.
//!
//! Every time rule of the protocol (pairing expiry, the 60-second idle drop,
//! the 30-second delivery timeout, the 10-minute rule for lost tabs) and the
//! engine's own limit on unauthenticated connections read the time from a
//! [`Clock`]. Production uses [`SystemClock`]; tests use [`ManualClock`] and
//! move time forward by hand, so no test sleeps for real minutes.
//!
//! The engine checks its deadlines on a short real-time tick
//! ([`crate::EngineConfig::tick`]), so after a test advances a
//! [`ManualClock`] the effect follows within one tick.

use std::fmt;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jiff::tz::TimeZone;

/// A monotonic clock. `now` is the time since an arbitrary fixed origin and
/// never goes backwards. It also says the time of day, which the messages
/// Galamay sends at a set time go by; that one can be changed by the user.
pub trait Clock: Send + Sync + fmt::Debug {
    /// The current time since the clock's origin.
    fn now(&self) -> Duration;

    /// The computer's time, in milliseconds since 1970.
    fn wall_ms(&self) -> i64 {
        system_ms()
    }

    /// The computer's time zone.
    fn time_zone(&self) -> TimeZone {
        TimeZone::system()
    }
}

fn system_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The real monotonic clock.
#[derive(Debug)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    /// A clock whose origin is now.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

/// A clock that moves only when told to. For tests.
#[derive(Debug)]
pub struct ManualClock {
    nanos: AtomicU64,
    /// The time of day when `nanos` was zero, in milliseconds since 1970.
    wall_base: AtomicI64,
    zone: Mutex<TimeZone>,
}

impl Default for ManualClock {
    fn default() -> Self {
        Self {
            nanos: AtomicU64::new(0),
            wall_base: AtomicI64::new(system_ms()),
            zone: Mutex::new(TimeZone::UTC),
        }
    }
}

impl ManualClock {
    /// A clock at time zero.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the time of day, as a user who changes the computer's time does,
    /// or as after a sleep. `now` is not moved.
    pub fn set_wall_ms(&self, ms: i64) {
        let since = i64::try_from(self.now().as_millis()).unwrap_or(i64::MAX);
        self.wall_base
            .store(ms.saturating_sub(since), Ordering::SeqCst);
    }

    /// Sets the time zone by its name, such as `Europe/Berlin`. Whether the
    /// name is known.
    pub fn set_time_zone(&self, name: &str) -> bool {
        let Ok(zone) = TimeZone::get(name) else {
            return false;
        };
        *self.zone.lock().unwrap_or_else(PoisonError::into_inner) = zone;
        true
    }

    /// Moves the clock forward by `by`.
    pub fn advance(&self, by: Duration) {
        let add = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
        let mut current = self.nanos.load(Ordering::SeqCst);
        loop {
            match self.nanos.compare_exchange_weak(
                current,
                current.saturating_add(add),
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break,
                Err(seen) => current = seen,
            }
        }
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_nanos(self.nanos.load(Ordering::SeqCst))
    }

    fn wall_ms(&self) -> i64 {
        let since = i64::try_from(self.now().as_millis()).unwrap_or(i64::MAX);
        self.wall_base.load(Ordering::SeqCst).saturating_add(since)
    }

    fn time_zone(&self) -> TimeZone {
        self.zone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_clock_moves_only_when_advanced() {
        let c = ManualClock::new();
        assert_eq!(c.now(), Duration::ZERO);
        c.advance(Duration::from_secs(61));
        assert_eq!(c.now(), Duration::from_secs(61));
        c.advance(Duration::MAX);
        assert!(c.now() >= Duration::from_secs(61));
    }

    #[test]
    fn system_clock_is_monotonic() {
        let c = SystemClock::new();
        let a = c.now();
        let b = c.now();
        assert!(b >= a);
    }
}

#[cfg(test)]
mod rest_tests;

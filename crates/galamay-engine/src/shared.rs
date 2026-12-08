//! State shared by the link server, the connection tasks and the core.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use galamay_protocol::wire::MessageId;
use tokio::sync::{broadcast, watch};

use crate::clock::Clock;
use crate::config::Limits;
use crate::events::EngineEvent;
use crate::pairing::Pairing;
use crate::taskstore::TaskStore;

/// Why the engine closes a connection: the WebSocket close code and reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kill {
    pub code: u16,
    pub reason: &'static str,
}

/// Section 2: nothing received for 60 seconds.
pub(crate) const KILL_IDLE: Kill = Kill {
    code: 1000,
    reason: "no message for 60 seconds",
};
/// The engine's own limit on connections that never say `hello`.
pub(crate) const KILL_UNAUTHENTICATED: Kill = Kill {
    code: 1008,
    reason: "no welcome within 30 seconds",
};
/// The oldest unauthenticated connection makes room for a new one.
pub(crate) const KILL_EVICTED: Kill = Kill {
    code: 1013,
    reason: "too many connections",
};
/// A newer session of the paired extension took over.
pub(crate) const KILL_REPLACED: Kill = Kill {
    code: 1000,
    reason: "replaced by a newer session",
};
/// The user removed the pairing.
pub(crate) const KILL_UNPAIRED: Kill = Kill {
    code: 1008,
    reason: "unpaired",
};
/// The engine stops.
pub(crate) const KILL_SHUTDOWN: Kill = Kill {
    code: 1001,
    reason: "engine stopped",
};
/// The peer does not read what the engine sends.
pub(crate) const KILL_SLOW: Kill = Kill {
    code: 1008,
    reason: "messages are not being read",
};

/// What a connection's writer sends.
#[derive(Debug)]
pub(crate) enum Outbound {
    /// One JSON frame.
    Text(String),
    /// A close frame; the writer stops after it.
    Close(Kill),
}

#[derive(Debug)]
pub(crate) struct ConnEntry {
    pub opened_at: Duration,
    pub last_inbound: Duration,
    pub authed: bool,
    pub kill: watch::Sender<Option<Kill>>,
}

/// Every open TCP connection of the link, from accept to close.
#[derive(Debug, Default)]
pub(crate) struct ConnTable {
    entries: HashMap<u64, ConnEntry>,
    next: u64,
}

impl ConnTable {
    /// Admits a new connection. At the limit, the oldest connection that
    /// has not said `hello` is closed to make room, so idle or half-open
    /// connections of a local program cannot lock the extension out. If
    /// every connection is authenticated, the new one is refused.
    pub(crate) fn admit(
        &mut self,
        now: Duration,
        max: usize,
    ) -> Option<(u64, watch::Receiver<Option<Kill>>)> {
        if self.entries.len() >= max.max(1) {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| !e.authed)
                .min_by_key(|(id, e)| (e.opened_at, **id))
                .map(|(id, _)| *id)?;
            if let Some(e) = self.entries.remove(&oldest) {
                let _ = e.kill.send(Some(KILL_EVICTED));
            }
        }
        self.next += 1;
        let id = self.next;
        let (tx, rx) = watch::channel(None);
        self.entries.insert(
            id,
            ConnEntry {
                opened_at: now,
                last_inbound: now,
                authed: false,
                kill: tx,
            },
        );
        Some((id, rx))
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.entries.remove(&id);
    }

    pub(crate) fn touch(&mut self, id: u64, now: Duration) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.last_inbound = now;
        }
    }

    pub(crate) fn set_authed(&mut self, id: u64) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.authed = true;
        }
    }

    pub(crate) fn kill(&self, id: u64, why: Kill) {
        if let Some(e) = self.entries.get(&id) {
            let _ = e.kill.send(Some(why));
        }
    }

    pub(crate) fn kill_all(&self, why: Kill) {
        for e in self.entries.values() {
            let _ = e.kill.send(Some(why));
        }
    }

    /// Closes connections that broke a time rule at `now`.
    pub(crate) fn reap(&self, now: Duration, idle: Duration, unauthenticated: Duration) {
        for e in self.entries.values() {
            if now.saturating_sub(e.last_inbound) >= idle {
                let _ = e.kill.send(Some(KILL_IDLE));
            } else if !e.authed && now.saturating_sub(e.opened_at) >= unauthenticated {
                let _ = e.kill.send(Some(KILL_UNAUTHENTICATED));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Shared by every part of the running engine.
#[derive(Debug)]
pub(crate) struct Shared {
    pub clock: Arc<dyn Clock>,
    pub limits: Limits,
    pub port: u16,
    pub app_version: String,
    pub events: broadcast::Sender<EngineEvent>,
    pairing: Mutex<Pairing>,
    conns: Mutex<ConnTable>,
    tasks: Mutex<TaskStore>,
    next_id: AtomicU64,
}

/// Locks a mutex, recovering the data if a thread panicked while holding
/// it. The engine never panics while holding these locks; recovering keeps
/// one bug from stopping the link for good.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Shared {
    pub(crate) fn new(
        clock: Arc<dyn Clock>,
        limits: Limits,
        port: u16,
        app_version: String,
        pairing: Pairing,
        tasks: TaskStore,
        events: broadcast::Sender<EngineEvent>,
    ) -> Self {
        Self {
            clock,
            limits,
            port,
            app_version,
            events,
            pairing: Mutex::new(pairing),
            conns: Mutex::new(ConnTable::default()),
            tasks: Mutex::new(tasks),
            next_id: AtomicU64::new(1),
        }
    }

    pub(crate) fn task_store(&self) -> MutexGuard<'_, TaskStore> {
        lock(&self.tasks)
    }

    pub(crate) fn now(&self) -> Duration {
        self.clock.now()
    }

    pub(crate) fn pairing(&self) -> MutexGuard<'_, Pairing> {
        lock(&self.pairing)
    }

    pub(crate) fn conns(&self) -> MutexGuard<'_, ConnTable> {
        lock(&self.conns)
    }

    /// A fresh message id. Ids are unique for the whole run of the engine,
    /// not only per connection, so an answer can never be matched to a
    /// message of an earlier connection by accident.
    pub(crate) fn msg_id(&self) -> Option<MessageId> {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed);
        MessageId::new(format!("e{n}")).ok()
    }

    pub(crate) fn emit(&self, ev: EngineEvent) {
        let _ = self.events.send(ev);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn admit_evicts_the_oldest_unauthenticated_connection_at_the_limit() {
        let mut t = ConnTable::default();
        let (a, rx_a) = t.admit(Duration::from_secs(1), 2).unwrap();
        let (b, _rx_b) = t.admit(Duration::from_secs(2), 2).unwrap();
        t.set_authed(b);
        let (_c, _rx_c) = t.admit(Duration::from_secs(3), 2).unwrap();
        assert_eq!(*rx_a.borrow(), Some(KILL_EVICTED));
        assert_eq!(t.len(), 2);
        let _ = a;
    }

    #[test]
    fn admit_refuses_when_every_connection_is_authenticated() {
        let mut t = ConnTable::default();
        let (a, _rx) = t.admit(Duration::ZERO, 1).unwrap();
        t.set_authed(a);
        assert!(t.admit(Duration::ZERO, 1).is_none());
    }

    #[test]
    fn idle_connections_are_dropped_after_60_seconds() {
        let mut t = ConnTable::default();
        let (a, rx) = t.admit(Duration::ZERO, 8).unwrap();
        t.set_authed(a);
        t.reap(
            Duration::from_secs(59),
            Duration::from_secs(60),
            Duration::from_secs(30),
        );
        assert_eq!(*rx.borrow(), None);
        t.touch(a, Duration::from_secs(59));
        t.reap(
            Duration::from_secs(118),
            Duration::from_secs(60),
            Duration::from_secs(30),
        );
        assert_eq!(*rx.borrow(), None);
        t.reap(
            Duration::from_secs(119),
            Duration::from_secs(60),
            Duration::from_secs(30),
        );
        assert_eq!(*rx.borrow(), Some(KILL_IDLE));
    }

    #[test]
    fn unauthenticated_connections_have_a_limited_lifetime() {
        let mut t = ConnTable::default();
        let (a, rx) = t.admit(Duration::ZERO, 8).unwrap();
        t.touch(a, Duration::from_secs(29));
        t.reap(
            Duration::from_secs(30),
            Duration::from_secs(60),
            Duration::from_secs(30),
        );
        assert_eq!(*rx.borrow(), Some(KILL_UNAUTHENTICATED));
    }
}

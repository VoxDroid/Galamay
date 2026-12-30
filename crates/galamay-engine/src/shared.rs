//! State shared by the link server, the connection tasks and the core.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use galamay_protocol::wire::MessageId;
use tokio::sync::{broadcast, watch};

use crate::clock::Clock;
use crate::config::{Limits, PAIR_RATE_BURST, PAIR_RATE_PER_SEC};
use crate::events::{BrowserFamily, EngineEvent};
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
/// The oldest idle connection makes room for a new one, or a newcomer is
/// refused because no connection is idle.
pub(crate) const KILL_EVICTED: Kill = Kill {
    code: 1013,
    reason: "too many connections",
};
/// An exchange did not end within 10 seconds of its first message.
pub(crate) const KILL_EXCHANGE_TIMEOUT: Kill = Kill {
    code: 1008,
    reason: "exchange not finished within 10 seconds",
};
/// `pair` beyond its rate limit.
pub(crate) const KILL_PAIR_BUSY: Kill = Kill {
    code: 1013,
    reason: "too many pairing requests",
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
    /// JSON frames written one right after another, taking one place in the
    /// queue: the messages after `welcome` (section 3, "After welcome"),
    /// which may be more than the queue holds.
    Batch(Vec<String>),
    /// A close frame; the writer stops after it.
    Close(Kill),
}

/// Where a connection is (section 2, "Limits").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Accepted, and no exchange running: may be closed to make room.
    Idle,
    /// In a pairing or session exchange that began at `since`: never closed
    /// to make room, closed when the exchange runs past its deadline.
    Exchange { since: Duration },
    /// The session: never closed to make room.
    Authed,
}

#[derive(Debug)]
pub(crate) struct ConnEntry {
    pub opened_at: Duration,
    pub last_inbound: Duration,
    pub phase: Phase,
    pub kill: watch::Sender<Option<Kill>>,
}

/// What [`ConnTable::admit`] decided for a newcomer.
#[derive(Debug)]
pub(crate) enum Admission {
    /// Admitted under this id; the receiver says when to close it.
    Admitted(u64, watch::Receiver<Option<Kill>>),
    /// No connection is idle: answer the upgrade, then close with code 1013.
    Refuse,
    /// No connection is idle and [`crate::config::MAX_REFUSALS`] refusals
    /// are being answered already: close without an answer.
    Drop,
}

/// Every open TCP connection of the link, from accept to close, and the
/// refusals being answered.
#[derive(Debug, Default)]
pub(crate) struct ConnTable {
    entries: HashMap<u64, ConnEntry>,
    next: u64,
    refusing: usize,
}

impl ConnTable {
    /// Admits a new connection. At the limit, the oldest idle connection is
    /// closed to make room, so idle or half-open connections of a local
    /// program cannot lock the extension out. A connection in an exchange
    /// and the session are never closed to make room: if no connection is
    /// idle, the newcomer is refused.
    pub(crate) fn admit(&mut self, now: Duration, max: usize, max_refusals: usize) -> Admission {
        if self.entries.len() >= max.max(1) {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, e)| e.phase == Phase::Idle)
                .min_by_key(|(id, e)| (e.opened_at, **id))
                .map(|(id, _)| *id)
                .and_then(|id| self.entries.remove(&id));
            let Some(oldest) = oldest else {
                if self.refusing >= max_refusals {
                    return Admission::Drop;
                }
                self.refusing += 1;
                return Admission::Refuse;
            };
            let _ = oldest.kill.send(Some(KILL_EVICTED));
        }
        self.next += 1;
        let id = self.next;
        let (tx, rx) = watch::channel(None);
        self.entries.insert(
            id,
            ConnEntry {
                opened_at: now,
                last_inbound: now,
                phase: Phase::Idle,
                kill: tx,
            },
        );
        Admission::Admitted(id, rx)
    }

    /// A refusal has been answered (or given up).
    pub(crate) fn refused(&mut self) {
        self.refusing = self.refusing.saturating_sub(1);
    }

    pub(crate) fn remove(&mut self, id: u64) {
        self.entries.remove(&id);
    }

    pub(crate) fn touch(&mut self, id: u64, now: Duration) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.last_inbound = now;
        }
    }

    pub(crate) fn set_phase(&mut self, id: u64, phase: Phase) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.phase = phase;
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

    /// Closes connections that broke a time rule at `now`: nothing received
    /// for `idle`, no `welcome` within `unauthenticated`, an exchange longer
    /// than `exchange`.
    pub(crate) fn reap(
        &self,
        now: Duration,
        idle: Duration,
        unauthenticated: Duration,
        exchange: Duration,
    ) {
        for e in self.entries.values() {
            let why = if now.saturating_sub(e.last_inbound) >= idle {
                Some(KILL_IDLE)
            } else {
                match e.phase {
                    Phase::Authed => None,
                    Phase::Exchange { since } if now.saturating_sub(since) >= exchange => {
                        Some(KILL_EXCHANGE_TIMEOUT)
                    }
                    _ if now.saturating_sub(e.opened_at) >= unauthenticated => {
                        Some(KILL_UNAUTHENTICATED)
                    }
                    _ => None,
                }
            };
            if let Some(why) = why {
                let _ = e.kill.send(Some(why));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// A token bucket in real time: rate limits are a defense, not a protocol
/// rule, so they do not use the injectable clock.
#[derive(Debug)]
pub(crate) struct Bucket {
    tokens: f64,
    burst: f64,
    per_sec: f64,
    last: Instant,
}

impl Bucket {
    pub(crate) fn new(burst: u32, per_sec: u32) -> Self {
        Self {
            tokens: f64::from(burst),
            burst: f64::from(burst),
            per_sec: f64::from(per_sec),
            last: Instant::now(),
        }
    }

    /// Takes one token; false when none is left.
    pub(crate) fn take(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.per_sec).min(self.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// How long the status names a browser that was refused because another one is
/// paired. Its extension tries again every few seconds while the browser is
/// in use, and at least every two minutes.
const TURNED_AWAY_FOR: Duration = Duration::from_secs(150);

/// Shared by every part of the running engine.
#[derive(Debug)]
pub(crate) struct Shared {
    pub clock: Arc<dyn Clock>,
    pub limits: Limits,
    pub port: u16,
    pub app_version: String,
    /// The extension in the app's own folder, as `welcome` names it.
    pub extension_version: Option<String>,
    /// The pairing record, in the engine's data folder: it names this engine
    /// where random bytes are drawn.
    pub home: PathBuf,
    pub events: broadcast::Sender<EngineEvent>,
    pairing: Mutex<Pairing>,
    pair_bucket: Mutex<Bucket>,
    /// The browser last refused because another one is paired, and when.
    turned_away: Mutex<Option<(Duration, BrowserFamily)>>,
    conns: Mutex<ConnTable>,
    tasks: Mutex<TaskStore>,
    next_id: AtomicU64,
    probes: Mutex<crate::probe::LastProbes>,
    /// The sites the extension listed on its session (`sites`).
    sites: Mutex<Vec<galamay_protocol::wire::SiteEntry>>,
    /// The notable events the control server reads.
    log: Mutex<crate::control::EventLog>,
    /// The home folder to write as `~` in text for the AI, or `None` to
    /// write every path in full ([`crate::EngineConfig::home_as_tilde`]).
    pub ai_home: Option<PathBuf>,
    /// The user's instruction files and skills.
    pub workstyle: crate::workstyle::WorkStyle,
    /// The web tools' runner, set once when the engine starts.
    pub web: std::sync::OnceLock<crate::web::Web>,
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
            extension_version: None,
            events,
            home: pairing.path().to_path_buf(),
            pairing: Mutex::new(pairing),
            pair_bucket: Mutex::new(Bucket::new(PAIR_RATE_BURST, PAIR_RATE_PER_SEC)),
            turned_away: Mutex::new(None),
            conns: Mutex::new(ConnTable::default()),
            tasks: Mutex::new(tasks),
            next_id: AtomicU64::new(1),
            probes: Mutex::new(crate::probe::LastProbes::default()),
            sites: Mutex::new(Vec::new()),
            log: Mutex::new(crate::control::EventLog::default()),
            ai_home: None,
            workstyle: crate::workstyle::WorkStyle::default(),
            web: std::sync::OnceLock::new(),
        }
    }

    /// Names the extension in the app's own folder in every `welcome`.
    pub(crate) fn with_extension_version(mut self, version: Option<String>) -> Self {
        self.extension_version = version;
        self
    }

    /// Keeps the sites the extension listed; empty when it has no session.
    pub(crate) fn set_sites(&self, sites: Vec<galamay_protocol::wire::SiteEntry>) {
        *lock(&self.sites) = sites;
    }

    /// The sites the extension listed on its session.
    pub(crate) fn sites(&self) -> Vec<galamay_protocol::wire::SiteEntry> {
        lock(&self.sites).clone()
    }

    /// Keeps a tab's newest probe report.
    pub(crate) fn set_probe(&self, report: crate::probe::ProbeReport) {
        lock(&self.probes).set(report);
    }

    /// A tab's newest probe report.
    pub(crate) fn last_probe(
        &self,
        tab: galamay_protocol::wire::TabId,
    ) -> Option<crate::probe::ProbeReport> {
        lock(&self.probes).get(tab)
    }

    /// Records a notable event for the control server (what, for which
    /// task and tab, in a sentence).
    pub(crate) fn note(
        &self,
        kind: &'static str,
        task: Option<&str>,
        tab: Option<i64>,
        text: &str,
    ) {
        lock(&self.log).push(crate::taskstore::now_ms(), kind, task, tab, text);
    }

    /// Records that a wire message was refused, with its code only.
    pub(crate) fn note_refused(&self, code: galamay_protocol::wire::ErrorCode) {
        self.note(
            "refused",
            None,
            None,
            &format!("a wire message was refused with code {}", code.as_str()),
        );
    }

    /// The recorded events after `after`, at most `limit`.
    pub(crate) fn notes(
        &self,
        after: Option<u64>,
        limit: usize,
    ) -> (Vec<crate::control::LogEvent>, u64) {
        let log = lock(&self.log);
        (log.read(after, limit), log.newest())
    }

    /// Sets [`Shared::ai_home`].
    pub(crate) fn with_ai_home(mut self, home: Option<PathBuf>) -> Self {
        self.ai_home = home;
        self
    }

    /// Sets [`Shared::workstyle`].
    pub(crate) fn with_workstyle(mut self, workstyle: crate::workstyle::WorkStyle) -> Self {
        self.workstyle = workstyle;
        self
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

    /// Reports every pairing code that ended since the last call as a
    /// `pairing_closed` event. Called right after each pairing operation, so
    /// the event follows the end of a code at once, and once.
    pub(crate) fn report_pairing_ends(&self) {
        let ended = self.pairing().take_ended();
        for e in ended {
            self.emit(EngineEvent::PairingClosed {
                reason: e.reason,
                cause: e.cause,
            });
        }
        let locked = self.pairing().take_lock_notice();
        if let Some(d) = locked {
            self.emit(EngineEvent::PairingLocked {
                remaining_secs: d.as_secs(),
            });
        }
    }

    pub(crate) fn conns(&self) -> MutexGuard<'_, ConnTable> {
        lock(&self.conns)
    }

    /// Whether a `pair` may be answered now (section 2: 10 per second for
    /// the whole engine, after a burst of 20).
    pub(crate) fn take_pair_token(&self) -> bool {
        lock(&self.pair_bucket).take()
    }

    /// A fresh message id. Ids are unique for the whole run of the engine,
    /// not only per connection, so an answer can never be matched to a
    /// message of an earlier connection by accident.
    pub(crate) fn msg_id(&self) -> Option<MessageId> {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed);
        MessageId::new(format!("e{n}")).ok()
    }

    /// Notes that an extension of another browser was refused, and tells the
    /// UI unless it was told of the same one a moment ago.
    pub(crate) fn turned_away(&self, browser: BrowserFamily) {
        let known = self.other_browser() == Some(browser);
        *lock(&self.turned_away) = Some((self.clock.now(), browser));
        if !known {
            self.emit(EngineEvent::OtherBrowser { browser });
        }
    }

    /// The browser refused in the last [`TURNED_AWAY_FOR`] because another one is paired.
    pub(crate) fn other_browser(&self) -> Option<BrowserFamily> {
        let (at, browser) = (*lock(&self.turned_away))?;
        (self.clock.now().saturating_sub(at) < TURNED_AWAY_FOR).then_some(browser)
    }

    pub(crate) fn emit(&self, ev: EngineEvent) {
        let _ = self.events.send(ev);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn admit(t: &mut ConnTable, at: u64, max: usize) -> (u64, watch::Receiver<Option<Kill>>) {
        match t.admit(Duration::from_secs(at), max, 2) {
            Admission::Admitted(id, rx) => (id, rx),
            other => panic!("{other:?}"),
        }
    }

    fn reap(t: &ConnTable, at: u64) {
        t.reap(
            Duration::from_secs(at),
            Duration::from_secs(60),
            Duration::from_secs(30),
            Duration::from_secs(10),
        );
    }

    #[test]
    fn admit_evicts_the_oldest_idle_connection_at_the_limit() {
        let mut t = ConnTable::default();
        let (a, rx_a) = admit(&mut t, 1, 3);
        let (b, rx_b) = admit(&mut t, 2, 3);
        let (c, rx_c) = admit(&mut t, 3, 3);
        t.set_phase(
            a,
            Phase::Exchange {
                since: Duration::from_secs(1),
            },
        );
        t.set_phase(b, Phase::Authed);
        let _ = admit(&mut t, 4, 3);
        // Neither the connection in an exchange nor the session made room.
        assert_eq!(*rx_a.borrow(), None);
        assert_eq!(*rx_b.borrow(), None);
        assert_eq!(*rx_c.borrow(), Some(KILL_EVICTED));
        assert_eq!(t.len(), 3);
        let _ = c;
    }

    #[test]
    fn admit_refuses_when_no_connection_is_idle_and_bounds_the_refusals() {
        let mut t = ConnTable::default();
        let (a, rx_a) = admit(&mut t, 0, 2);
        let (b, rx_b) = admit(&mut t, 0, 2);
        t.set_phase(a, Phase::Authed);
        t.set_phase(
            b,
            Phase::Exchange {
                since: Duration::ZERO,
            },
        );
        assert!(matches!(t.admit(Duration::ZERO, 2, 2), Admission::Refuse));
        assert!(matches!(t.admit(Duration::ZERO, 2, 2), Admission::Refuse));
        assert!(matches!(t.admit(Duration::ZERO, 2, 2), Admission::Drop));
        t.refused();
        assert!(matches!(t.admit(Duration::ZERO, 2, 2), Admission::Refuse));
        assert_eq!(*rx_a.borrow(), None);
        assert_eq!(*rx_b.borrow(), None);
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn idle_connections_are_dropped_after_60_seconds() {
        let mut t = ConnTable::default();
        let (a, rx) = admit(&mut t, 0, 8);
        t.set_phase(a, Phase::Authed);
        reap(&t, 59);
        assert_eq!(*rx.borrow(), None);
        t.touch(a, Duration::from_secs(59));
        reap(&t, 118);
        assert_eq!(*rx.borrow(), None);
        reap(&t, 119);
        assert_eq!(*rx.borrow(), Some(KILL_IDLE));
    }

    #[test]
    fn unauthenticated_connections_have_a_limited_lifetime() {
        let mut t = ConnTable::default();
        let (a, rx) = admit(&mut t, 0, 8);
        t.touch(a, Duration::from_secs(29));
        reap(&t, 30);
        assert_eq!(*rx.borrow(), Some(KILL_UNAUTHENTICATED));
    }

    #[test]
    fn an_exchange_has_ten_seconds() {
        let mut t = ConnTable::default();
        let (a, rx) = admit(&mut t, 0, 8);
        t.set_phase(
            a,
            Phase::Exchange {
                since: Duration::from_secs(5),
            },
        );
        t.touch(a, Duration::from_secs(14));
        reap(&t, 14);
        assert_eq!(*rx.borrow(), None);
        reap(&t, 15);
        assert_eq!(*rx.borrow(), Some(KILL_EXCHANGE_TIMEOUT));
    }
}

#[cfg(test)]
mod rest_tests;

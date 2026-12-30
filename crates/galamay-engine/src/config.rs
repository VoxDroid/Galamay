//! Engine configuration.
//!
//! The protocol's own numbers (port range, 1 MiB frames, 120-second codes,
//! 5 attempts, 60-second idle drop, 30-second delivery timeout, 10-minute
//! rule, 40 steps, 2 format errors) are constants, not settings: the spec
//! fixes them. [`Limits`] holds only the engine's own defenses, which the
//! spec leaves open.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use galamay_node::NodeOptions;
use galamay_protocol::wire::ApprovalMode;

use crate::clock::{Clock, SystemClock};
use crate::extras::ExtraBackends;

/// First port of the link (section 2).
pub const FIRST_PORT: u16 = 47615;
/// Last port of the link (section 2).
pub const LAST_PORT: u16 = 47624;
/// The engine drops a connection that sent nothing for this long
/// (section 2).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// A pairing or session exchange must end within this long of its first
/// message (section 2), measured on the engine's clock.
pub const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(10);
/// `pair` is answered at most this many times per second for the whole
/// engine (section 2), in real time.
pub const PAIR_RATE_PER_SEC: u32 = 10;
/// The burst `pair` may use before [`PAIR_RATE_PER_SEC`] applies.
pub const PAIR_RATE_BURST: u32 = 20;
/// Newcomers refused with code 1013 at once (section 2). Beyond this a
/// newcomer is closed without an answer.
pub const MAX_REFUSALS: usize = 16;
/// A `send_text` without a `delivery` for this long counts as failed
/// (section 9).
pub const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);
/// A task whose tab has not come back this long after the connection was
/// lost ends with `failed` (section 9).
pub const TAB_RETURN_TIMEOUT: Duration = Duration::from_secs(600);
/// Steps after which a task pauses (section 9).
pub const MAX_STEPS: u32 = 40;
/// Format errors in a row after which a task pauses (section 5).
pub const MAX_FORMAT_ERRORS: u32 = 2;
/// Longest task goal, in characters (section 9).
pub const MAX_GOAL_CHARS: usize = 500;

/// The engine's own defenses against a local program that abuses the link.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Most TCP connections open at once, authenticated or not. At the
    /// limit the oldest idle connection (one that has not begun an
    /// exchange) is closed to make room; if none is idle, the newcomer is
    /// refused with code 1013. A connection in an exchange and the session
    /// are never closed to make room.
    pub max_connections: usize,
    /// How long a connection may stay open without a successful `hello`,
    /// measured on the engine's clock. Pairing and `hello` take well under a
    /// second, so this only ends connections that are not the extension.
    pub unauthenticated_lifetime: Duration,
    /// Real time allowed for the HTTP upgrade request to arrive.
    pub handshake_timeout: Duration,
    /// Messages a connection may send in a burst.
    pub rate_burst: u32,
    /// Messages per second a connection may send on average. A connection
    /// that sends faster is closed with code 1008.
    pub rate_per_sec: u32,
    /// Frames waiting to be written to one connection. A peer that does not
    /// read and lets this fill up is closed.
    pub outbound_queue: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: 16,
            unauthenticated_lifetime: Duration::from_secs(30),
            handshake_timeout: Duration::from_secs(10),
            rate_burst: 400,
            rate_per_sec: 200,
            outbound_queue: 1024,
        }
    }
}

/// How to start an [`crate::Engine`].
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// The data folder. The node keeps its journal, blob store and trash
    /// here and the engine its pairing record; the node never lets a tool
    /// touch this folder.
    pub data_dir: PathBuf,
    /// The port. `None` tries 47615 to 47624 in order (section 2). A given
    /// port is used as is, without trying others; `Some(0)` lets the
    /// operating system choose, which tests use.
    pub port: Option<u16>,
    /// The clock for every time rule.
    pub clock: Arc<dyn Clock>,
    /// How often deadlines are checked, in real time.
    pub tick: Duration,
    /// The engine's own limits.
    pub limits: Limits,
    /// Options for the node (for example the home folder for `~`).
    pub node_options: NodeOptions,
    /// The version reported in `welcome`.
    pub app_version: String,
    /// The version of the browser extension in the folder the app keeps for
    /// loading it unpacked, reported in `welcome`; `None` when there is none.
    pub extension_version: Option<String>,
    /// Write the user's home folder as `~` in text for the AI: the
    /// instruction block and result bodies (PRIVACY.md). Approvals, History
    /// and every local record keep full paths. On by default; the home
    /// folder is [`NodeOptions::home`].
    pub home_as_tilde: bool,
    /// Whether Galamay runs with administrator rights. `None` (the default,
    /// and what every product caller uses) checks the real thing; `Some`
    /// says it, so a test does not depend on who runs it. Commands are
    /// refused while it is true.
    pub elevated: Option<bool>,
    /// Where the extra tools reach the clipboard, the screens and the
    /// machine. Starts as backends that reach nothing; the desktop app sets
    /// [`ExtraBackends::system`], and tests set fakes.
    pub extras: ExtraBackends,
    /// The approval mode of a data folder used for the first time (section
    /// 7, "Approval modes"): one with no journal yet. It is written to the
    /// mode record at once. A data folder that was used before starts in the
    /// mode its record holds, and in `manual` without one. `Manual` here;
    /// the desktop app sets `Bypass`.
    pub first_mode: ApprovalMode,
}

impl EngineConfig {
    /// Defaults for a data folder: ports 47615 to 47624, the system clock,
    /// a 200 ms tick, default limits and node options.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            port: None,
            clock: Arc::new(SystemClock::new()),
            tick: Duration::from_millis(200),
            limits: Limits::default(),
            node_options: NodeOptions::default(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            extension_version: None,
            home_as_tilde: true,
            elevated: None,
            extras: ExtraBackends::unavailable(),
            first_mode: ApprovalMode::Manual,
        }
    }
}

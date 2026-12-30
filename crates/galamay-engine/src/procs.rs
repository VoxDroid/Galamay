//! Processes the AI starts with `proc.run` (section 6, "Commands"): starting
//! them in a job object, their output and log files, waits, stops, and what
//! the AI, the side panel and the desktop app see of them.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use galamay_node::{Node, OpenRun, ReadForm, RunEnd, RunStart};
use galamay_protocol::wire::{MAX_PROCESS_ENTRIES, ProcessEnd, ProcessEntry, TabId};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::core::JobMsg;
use crate::events::EngineEvent;
use crate::shared::Shared;
use crate::terminal::{ShellStart, Vars};

/// The file the process settings are kept in, in the data folder.
pub const PROCESS_SETTINGS_FILE: &str = "process-settings.json";
/// The folder of the process logs, in the data folder.
pub const PROCESS_LOG_FOLDER: &str = "processes";

/// Default longest wait of a command in the foreground, in seconds.
pub const DEFAULT_MAX_WAIT_SECS: u64 = 600;
/// Default wait of a command in the foreground, in seconds.
const FOREGROUND_WAIT: u64 = 120;
/// Default first wait of a command started in the background, in seconds.
const BACKGROUND_WAIT: u64 = 5;
/// Most processes running at once.
pub const MAX_RUNNING: usize = 8;
/// Most background processes running at once in one chat.
pub const MAX_BACKGROUND_PER_CHAT: usize = 4;
/// Ended processes kept in memory.
const KEEP_ENDED: usize = 32;
/// The shortest and longest time limit a restart passes on, in seconds.
const RESTART_LIMIT_MIN: u64 = 60;
const RESTART_LIMIT_MAX: u64 = 86_400;
/// Output after which a command is stopped, in bytes.
const OUTPUT_CAP: u64 = 256 * 1024 * 1024;
/// A line is written out after this long without a line break.
const PARTIAL_AFTER: Duration = Duration::from_secs(2);
/// A longer line is split.
const LINE_SPLIT: usize = 8_000;
/// Output kept in memory per process: the start and the end.
const HEAD_CHARS: usize = 16 * 1024;
const TAIL_CHARS: usize = 512 * 1024;
/// Log segments: size, and how many are kept per process.
const SEGMENT_BYTES: u64 = 32 * 1024 * 1024;
const SEGMENTS_KEPT: usize = 4;
/// All logs together, and how many files, at most.
const LOGS_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const LOGS_MAX_FILES: usize = 500;
/// One index point per this many log lines.
const INDEX_EVERY: u64 = 256;
/// Leftovers in a job are ended this long after its first process exits.
const LEFTOVER_GRACE: Duration = Duration::from_secs(2);
/// The excerpt of a command's output in its `proc.run` result.
const EXCERPT_HEAD: usize = 2_000;
const EXCERPT_TAIL: usize = 5_000;
/// Most characters of output on a command's card, from its end.
const CARD_TAIL_CHARS: usize = 3_000;
/// Most characters of the lines one `proc.read` returns.
const READ_CHARS_NEW: usize = 6_000;
const READ_CHARS: usize = 7_000;
/// Most bytes of a log one search reads.
const SEARCH_BYTES: u64 = 64 * 1024 * 1024;
/// Most matches one search returns.
const SEARCH_MATCHES: usize = 200;

/// What happens to the AI's background processes when Galamay quits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnQuit {
    /// They are stopped (the default). A crash ends them too.
    #[default]
    Stop,
    /// Background processes started while this is set keep running; their
    /// output goes straight to their log files. Galamay cannot stop them
    /// after it quit or crashed.
    LeaveRunning,
}

/// When results tell the AI the local time and time zone offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalTime {
    /// While commands are on for some folder (the default).
    #[default]
    WhileCommandsOn,
    /// Never.
    Off,
}

/// How long process logs are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogRetention {
    /// 7 days after they were last written (the default).
    #[default]
    SevenDays,
    /// Until cleared; the size caps still apply.
    Forever,
}

/// The process settings the desktop app changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessSettings {
    /// What happens to background processes when Galamay quits.
    #[serde(default)]
    pub on_quit: OnQuit,
    /// When results carry the local time.
    #[serde(default)]
    pub local_time: LocalTime,
    /// How long logs are kept.
    #[serde(default)]
    pub log_retention: LogRetention,
    /// The longest wait a command in the foreground may ask for, in seconds
    /// (60 to 3,600).
    #[serde(default = "default_max_wait")]
    pub max_wait_secs: u64,
}

fn default_max_wait() -> u64 {
    DEFAULT_MAX_WAIT_SECS
}

impl Default for ProcessSettings {
    fn default() -> Self {
        Self {
            on_quit: OnQuit::Stop,
            local_time: LocalTime::WhileCommandsOn,
            log_retention: LogRetention::SevenDays,
            max_wait_secs: DEFAULT_MAX_WAIT_SECS,
        }
    }
}

/// A TCP port a process listens on, as the desktop app's Processes view
/// shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenPort {
    /// The port number.
    pub port: u16,
    /// The address it listens on, such as `127.0.0.1` or `::`.
    pub address: String,
    /// The process id of the program that listens: the process
    /// itself or something it started.
    pub pid: u32,
    /// That program's file name.
    pub name: String,
}

/// One process, as the desktop app's Processes view shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    /// `p3`; empty for a process of an earlier run of Galamay.
    pub id: String,
    /// The chat it belongs to.
    pub chat: String,
    /// That chat as people read it: site and title when it started.
    /// Default (only `chat`, here empty) for a process of an earlier run.
    pub chat_label: galamay_protocol::wire::ChatLabel,
    /// The tab that started it.
    pub tab: Option<TabId>,
    /// The task that started it.
    pub task: String,
    /// Its journal step.
    pub step: u32,
    /// The card of its call.
    pub card_id: String,
    /// The program, resolved.
    pub program: String,
    /// The arguments.
    pub args: Vec<String>,
    /// The command line; for a line of a terminal, the line as typed,
    /// without the shell's own arguments.
    pub line: String,
    /// The working folder.
    pub cwd: String,
    /// Whether it runs in the background.
    pub background: bool,
    /// Whether it still runs.
    pub running: bool,
    /// Its state in plain words.
    pub state: String,
    /// How it ended; `None` while it runs, and for one of an earlier run
    /// that may still run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<ProcessEnd>,
    /// Its exit code, once it exited by itself.
    pub exit_code: Option<i64>,
    /// When it started, in milliseconds since 1970.
    pub started_at: i64,
    /// How long it has run or ran, in milliseconds.
    pub running_ms: u64,
    /// Milliseconds since its last output.
    pub last_output_ms_ago: Option<u64>,
    /// Milliseconds left before its time limit.
    pub limit_left_ms: Option<u64>,
    /// Who stopped it: `ai`, `user`, `limit` or `galamay`.
    pub stopped_by: Option<String>,
    /// Output lines and bytes so far.
    pub output_lines: u64,
    /// Output bytes so far.
    pub output_bytes: u64,
    /// Its log file.
    pub log: Option<String>,
    /// Why its log stopped, when it did.
    pub log_problem: Option<String>,
    /// Its process id on this computer.
    pub pid: Option<u32>,
    /// Whether it keeps running when Galamay quits.
    pub detached: bool,
    /// True for a process of an earlier run of Galamay, listed from the
    /// journal.
    pub earlier: bool,
    /// The TCP ports the process, or what it started, listens on now.
    /// Filled when the processes are listed, not in the events that carry
    /// one process.
    #[serde(default)]
    pub ports: Vec<ListenPort>,
    /// How many times it was restarted (section 6, `proc.restart`).
    #[serde(default)]
    pub restarts: u32,
    /// Whether a restart is possible: it runs in the background, or was
    /// moved there, and Galamay has what it needs to start it again.
    #[serde(default)]
    pub can_restart: bool,
    /// Whether its standard input is open, so `proc.write` can type into it.
    #[serde(default)]
    pub takes_input: bool,
}

/// Lines of a process's output, for the desktop app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputPage {
    /// The first line returned.
    pub from: u64,
    /// The last line returned; `from - 1` when none.
    pub to: u64,
    /// The lines, each `<n> <o|e> <seconds>| <text>`.
    pub lines: Vec<String>,
    /// Lines in all so far.
    pub total: u64,
    /// When lines before `from` are gone, why.
    pub gap: Option<String>,
}

// ---------------------------------------------------------------------------
// Output lines

/// One line of output: its number, stream, time since start in tenths of a
/// second, its text (escaped), and whether it goes on in the next entry.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    n: u64,
    err: bool,
    tenths: u64,
    text: String,
    cont: bool,
}

impl Entry {
    fn marker(&self) -> &'static str {
        match (self.err, self.cont) {
            (false, false) => "o",
            (false, true) => "o+",
            (true, false) => "e",
            (true, true) => "e+",
        }
    }

    fn time(&self) -> String {
        format!("{}.{}", self.tenths / 10, self.tenths % 10)
    }

    /// As the log file writes it.
    fn log_line(&self) -> String {
        format!("{} {}| {}\n", self.marker(), self.time(), self.text)
    }

    /// As `proc.read` and the app show it.
    fn shown(&self) -> String {
        format!(
            "{} {} {}| {}",
            self.n,
            self.marker(),
            self.time(),
            self.text
        )
    }

    fn parse(n: u64, line: &str) -> Option<Entry> {
        let (head, text) = line.split_once("| ")?;
        let (marker, time) = head.split_once(' ')?;
        let (secs, tenth) = time.split_once('.')?;
        let tenths = secs.parse::<u64>().ok()? * 10 + tenth.parse::<u64>().ok()?;
        let (err, cont) = match marker {
            "o" => (false, false),
            "o+" => (false, true),
            "e" => (true, false),
            "e+" => (true, true),
            _ => return None,
        };
        Some(Entry {
            n,
            err,
            tenths,
            text: text.trim_end_matches(['\n', '\r']).to_string(),
            cont,
        })
    }
}

/// Text as a line shows it: escaped as section 7 item 11 says, tabs kept.
fn clean(text: &str) -> String {
    text.split('\t')
        .map(galamay_protocol::text::shown)
        .collect::<Vec<_>>()
        .join("\t")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Esc {
    #[default]
    None,
    Start,
    Csi,
    Osc,
    OscTail,
}

/// Turns a byte stream into lines: UTF-8 with U+FFFD for invalid bytes,
/// terminal escape sequences removed, a lone carriage return keeping only
/// the text after it, long lines split.
#[derive(Debug, Default)]
pub(crate) struct Decoder {
    pending: Vec<u8>,
    line: String,
    len: usize,
    cr: bool,
    esc: Esc,
}

impl Decoder {
    fn emit(&mut self, cont: bool, out: &mut Vec<(String, bool)>) {
        out.push((clean(&self.line), cont));
        self.line.clear();
        self.len = 0;
    }

    fn push(&mut self, c: char, out: &mut Vec<(String, bool)>) {
        match self.esc {
            Esc::Start => {
                self.esc = match c {
                    '[' => Esc::Csi,
                    ']' => Esc::Osc,
                    _ => Esc::None,
                };
                return;
            }
            Esc::Csi => {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    self.esc = Esc::None;
                }
                return;
            }
            Esc::Osc => {
                if c == '\u{7}' {
                    self.esc = Esc::None;
                } else if c == '\u{1b}' {
                    self.esc = Esc::OscTail;
                }
                return;
            }
            Esc::OscTail => {
                self.esc = Esc::None;
                return;
            }
            Esc::None => {}
        }
        if self.cr {
            self.cr = false;
            if c == '\n' {
                self.emit(false, out);
                return;
            }
            self.line.clear();
            self.len = 0;
        }
        match c {
            '\u{1b}' => self.esc = Esc::Start,
            '\r' => self.cr = true,
            '\n' => self.emit(false, out),
            _ => {
                self.line.push(c);
                self.len += 1;
                if self.len >= LINE_SPLIT {
                    self.emit(true, out);
                }
            }
        }
    }

    /// Decodes a chunk; returns the lines it completed.
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        let mut i = 0;
        while i < buf.len() {
            match std::str::from_utf8(&buf[i..]) {
                Ok(s) => {
                    for c in s.chars() {
                        self.push(c, &mut out);
                    }
                    break;
                }
                Err(e) => {
                    let valid = e.valid_up_to();
                    // Valid up to there, so nothing is replaced in it.
                    for c in String::from_utf8_lossy(&buf[i..i + valid]).chars() {
                        self.push(c, &mut out);
                    }
                    match e.error_len() {
                        Some(n) => {
                            self.push('\u{FFFD}', &mut out);
                            i += valid + n;
                        }
                        None => {
                            self.pending = buf[i + valid..].to_vec();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// Whether a line is waiting for its end.
    pub(crate) fn has_partial(&self) -> bool {
        !self.line.is_empty() || !self.pending.is_empty()
    }

    /// Writes out a line still open: after a pause, or at the end.
    pub(crate) fn flush(&mut self, at_end: bool) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if !self.pending.is_empty() {
            self.pending.clear();
            self.line.push('\u{FFFD}');
        }
        if !self.line.is_empty() {
            self.emit(!at_end, &mut out);
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Logs

/// The file at `path`, read from `offset` on.
fn open_at(path: &Path, offset: u64) -> std::io::Result<File> {
    File::open(path).and_then(|mut f| f.seek(SeekFrom::Start(offset)).map(|_| f))
}

#[derive(Debug)]
struct Log {
    base: PathBuf,
    seg: u32,
    file: Option<File>,
    seg_bytes: u64,
    /// Kept segments: number and first line.
    segs: VecDeque<(u32, u64)>,
    /// Points to find a line: line, segment, byte offset.
    index: Vec<(u64, u32, u64)>,
    /// Lines up to this one were removed to save space.
    removed_upto: u64,
    problem: Option<String>,
    /// The user removed its files; the process may start again.
    cleared: bool,
    header: Vec<String>,
}

impl Log {
    fn seg_path(base: &Path, seg: u32) -> PathBuf {
        let name = base
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if seg == 0 {
            base.with_file_name(format!("{name}.log"))
        } else {
            base.with_file_name(format!("{name}.{seg}.log"))
        }
    }

    fn create(base: PathBuf, header: Vec<String>) -> Log {
        let mut log = Log {
            base,
            seg: 0,
            file: None,
            seg_bytes: 0,
            segs: VecDeque::new(),
            index: Vec::new(),
            removed_upto: 0,
            problem: None,
            cleared: false,
            header,
        };
        log.open_segment(1);
        log
    }

    fn fail(&mut self, e: &std::io::Error) {
        self.file = None;
        self.problem = Some(if e.kind() == std::io::ErrorKind::StorageFull {
            "Log stopped: the disk is full.".into()
        } else {
            format!("Log stopped: {e}.")
        });
    }

    fn open_segment(&mut self, first_line: u64) {
        let path = Log::seg_path(&self.base, self.seg);
        let opened = OpenOptions::new().create(true).append(true).open(&path);
        match opened {
            Ok(mut f) => {
                let mut head = String::new();
                for h in &self.header {
                    head.push_str("# ");
                    head.push_str(h);
                    head.push('\n');
                }
                if self.seg > 0 {
                    head.push_str(&format!("# continued, part {}\n", self.seg + 1));
                }
                let written = galamay_node::fault::at("procs.log_head", &path)
                    .and_then(|()| f.write_all(head.as_bytes()));
                if let Err(e) = written {
                    self.fail(&e);
                    return;
                }
                self.seg_bytes = head.len() as u64;
                self.file = Some(f);
                self.segs.push_back((self.seg, first_line));
                self.index.push((first_line, self.seg, self.seg_bytes));
            }
            Err(e) => self.fail(&e),
        }
    }

    fn write(&mut self, e: &Entry) {
        if self.problem.is_some() {
            return;
        }
        if self.seg_bytes >= SEGMENT_BYTES {
            self.seg += 1;
            self.open_segment(e.n);
            let over = self.segs.len().saturating_sub(SEGMENTS_KEPT);
            for (old, _) in self.segs.drain(..over) {
                let _ = fs::remove_file(Log::seg_path(&self.base, old));
                self.index.retain(|(_, s, _)| *s != old);
            }
            // The first segment kept begins after what was removed.
            self.removed_upto = self
                .segs
                .front()
                .map_or(self.removed_upto, |(_, first)| first.saturating_sub(1));
            if self.problem.is_some() {
                return;
            }
        } else if e.n.is_multiple_of(INDEX_EVERY) {
            self.index.push((e.n, self.seg, self.seg_bytes));
        }
        let line = e.log_line();
        let Some(f) = self.file.as_mut() else {
            return;
        };
        match f.write_all(line.as_bytes()) {
            Ok(()) => self.seg_bytes += line.len() as u64,
            Err(err) => self.fail(&err),
        }
    }

    fn footer(&mut self, text: &str) {
        if let Some(f) = self.file.as_mut() {
            let _ = f.write_all(format!("# ended: {text}\n").as_bytes());
        }
        self.file = None;
    }

    fn path(&self) -> PathBuf {
        Log::seg_path(&self.base, self.seg)
    }

    /// Opens the log again after its end was written, for a process that
    /// starts again: the lines go on after the old ones, in the same file, or
    /// from line `next` on in a new one when the old ones were cleared.
    fn resume(&mut self, next: u64) {
        if std::mem::take(&mut self.cleared) {
            self.problem = None;
            self.segs.clear();
            self.index.clear();
            self.removed_upto = next.saturating_sub(1);
            self.seg += 1;
            self.open_segment(next);
            return;
        }
        if self.problem.is_some() || self.file.is_some() {
            return;
        }
        match OpenOptions::new().append(true).open(self.path()) {
            Ok(f) => {
                self.seg_bytes = f.metadata().map_or(self.seg_bytes, |m| m.len());
                self.file = Some(f);
            }
            Err(e) => self.fail(&e),
        }
    }

    fn files(&self) -> Vec<PathBuf> {
        self.segs
            .iter()
            .map(|(s, _)| Log::seg_path(&self.base, *s))
            .collect()
    }

    /// Reads lines from `from` on, until `keep` says stop. Returns whether
    /// the log could be read.
    fn scan(&self, from: u64, mut keep: impl FnMut(Entry, u64) -> bool) -> bool {
        let Some(&(mut line, mut seg, offset)) =
            self.index.iter().rev().find(|(l, _, _)| *l <= from)
        else {
            return false;
        };
        let mut offset = offset;
        let mut read_bytes = 0u64;
        loop {
            let path = Log::seg_path(&self.base, seg);
            let Ok(f) = open_at(&path, offset) else {
                return false;
            };
            let reader = BufReader::new(f);
            for raw in reader.split(b'\n') {
                let Ok(raw) = galamay_node::fault::at("procs.log_line", &path).and(raw) else {
                    return true;
                };
                read_bytes += raw.len() as u64 + 1;
                let text = String::from_utf8_lossy(&raw);
                if text.starts_with('#') {
                    continue;
                }
                if line >= from {
                    if let Some(e) = Entry::parse(line, &text) {
                        if !keep(e, read_bytes) {
                            return true;
                        }
                    }
                }
                line += 1;
            }
            match self.segs.iter().find(|(s, _)| *s > seg) {
                Some(&(next, first)) => {
                    seg = next;
                    line = first;
                    offset = 0;
                }
                None => return true,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Processes

#[derive(Debug, Default)]
struct Output {
    head: Vec<Entry>,
    head_chars: usize,
    tail: VecDeque<Entry>,
    tail_chars: usize,
    lines: u64,
    chars: u64,
    bytes: u64,
    last_at: Option<Instant>,
}

impl Output {
    fn push(&mut self, e: Entry) {
        let n = e.text.chars().count() + 1;
        self.chars += n as u64;
        if self.head_chars < HEAD_CHARS {
            self.head_chars += n;
            self.head.push(e.clone());
        }
        self.tail_chars += n;
        self.tail.push_back(e);
        while self.tail_chars > TAIL_CHARS && self.tail.len() > 1 {
            let gone = self.tail.pop_front();
            self.tail_chars -= gone.map_or(0, |old| old.text.chars().count() + 1);
        }
    }

    /// The lines from `from` to `to` that are still in memory.
    fn range(&self, from: u64, to: u64) -> Vec<Entry> {
        let first_tail = self.tail.front().map_or(u64::MAX, |e| e.n);
        let mut out: Vec<Entry> = self
            .head
            .iter()
            .filter(|e| e.n >= from && e.n <= to && e.n < first_tail)
            .cloned()
            .collect();
        out.extend(
            self.tail
                .iter()
                .filter(|e| e.n >= from && e.n <= to)
                .cloned(),
        );
        out
    }
}

/// Why a process ended other than by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopBy {
    Ai,
    User,
    Limit,
    WaitLimit,
    TooMuch,
    Galamay,
    TaskEnded,
}

/// How a process stands, in the words of the user's own lists. `Proc::state`
/// and the log are written for the AI, where "you" is the AI.
fn state_for_user(state: &str) -> String {
    const AI: &str = "stopped by you";
    const USER: &str = "stopped by the user";
    if let Some(rest) = state.strip_prefix(AI) {
        format!("stopped by the AI{rest}")
    } else if let Some(rest) = state.strip_prefix(USER) {
        format!("stopped by you{rest}")
    } else {
        state.to_string()
    }
}

impl StopBy {
    fn who(self) -> &'static str {
        match self {
            StopBy::Ai => "ai",
            StopBy::User => "user",
            StopBy::Limit | StopBy::WaitLimit | StopBy::TooMuch => "limit",
            StopBy::Galamay | StopBy::TaskEnded => "galamay",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Kill,
}

/// Text for the standard input of a process, and whether the input closes
/// after it. The answer says whether the program took it.
#[derive(Debug)]
struct Typed {
    bytes: Vec<u8>,
    end: bool,
    taken: std::sync::mpsc::Sender<std::io::Result<()>>,
}

/// How long `proc.write` waits for the program to take the text.
const TAKE_WAIT: Duration = Duration::from_secs(5);
/// Default wait of `proc.write` for output, in seconds.
const TYPED_WAIT: u64 = 5;
/// Output that stops for this long has answered the text typed.
const TYPED_QUIET: Duration = Duration::from_millis(400);

#[derive(Debug)]
struct Proc {
    n: u64,
    id: String,
    chat: String,
    label: galamay_protocol::wire::ChatLabel,
    tab: TabId,
    task: String,
    step: u32,
    card_id: String,
    program: PathBuf,
    args: Vec<String>,
    line: String,
    cwd: PathBuf,
    background: bool,
    detached: bool,
    pid: Option<u32>,
    started: Instant,
    /// Where the times of its output lines count from: the first start.
    origin: Instant,
    started_wall: SystemTime,
    ended: Option<Instant>,
    exit_code: Option<i64>,
    could_not_start: Option<String>,
    stop_by: Option<StopBy>,
    moved_at_wait: Option<u64>,
    limit: Option<Instant>,
    /// The time limit as seconds after the start, for a restart.
    limit_secs: Option<u64>,
    /// How many times it was started again.
    restarts: u32,
    /// For a command in the foreground: when its wait ends, and whether the
    /// user or a message moved it to the background.
    deadline: Option<Instant>,
    to_background: bool,
    out: Output,
    log: Option<Log>,
    /// The last line this chat's AI read with `proc.read`.
    cursor: u64,
    /// What the AI last heard of it in process news.
    news_lines: u64,
    news_end: bool,
    /// Its end was in the result of a call (`proc.run` or `proc.list`).
    end_shown: bool,
    control: Option<tokio::sync::mpsc::UnboundedSender<Control>>,
    streams_open: u32,
    /// Whether it was started with its input open, for a restart.
    input: bool,
    /// Its standard input, while it is open.
    stdin: Option<tokio::sync::mpsc::UnboundedSender<Typed>>,
    /// What was typed after the last line end.
    unended: String,
    /// The line of a terminal it runs, with the environment it got.
    shell: Option<(ShellStart, Vars)>,
    /// That line as typed, from before the shell starts: what the process
    /// is called, in place of the shell and its arguments.
    typed: Option<String>,
}

impl Proc {
    fn running(&self) -> bool {
        self.ended.is_none()
    }

    /// Keeps `control`, the way to end the process, now that the system has
    /// started it. It counted as running before that, so its end may have been
    /// asked for with nobody there to hear it: it is told now. One that Galamay
    /// left running because it quits meanwhile (`closed`) is not held on to.
    fn take_hold(&mut self, control: tokio::sync::mpsc::UnboundedSender<Control>, closed: bool) {
        if self.stop_by.is_some() {
            let _ = control.send(Control::Kill);
        }
        self.control = (!(closed && self.detached)).then_some(control);
    }

    fn short_command(&self, max: usize) -> String {
        let s = match &self.typed {
            Some(line) => line.trim().to_owned(),
            None => {
                let mut s = self
                    .program
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                for a in &self.args {
                    s.push(' ');
                    s.push_str(a);
                }
                s
            }
        };
        let s = clean(&s.replace(['\n', '\r'], " "));
        if s.chars().count() > max {
            let mut cut: String = s.chars().take(max.saturating_sub(1)).collect();
            cut.push('…');
            cut
        } else {
            s
        }
    }

    /// What a notification calls it: the program of its line, its command
    /// for a build tool, then its id. A notification shows on a locked
    /// screen too, so it takes no other word, and none that is not a short
    /// plain name; with none left, the id alone.
    fn news_name(&self) -> String {
        let line = match &self.typed {
            Some(line) => line.clone(),
            None => {
                let program = self
                    .program
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                std::iter::once(program)
                    .chain(self.args.iter().cloned())
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        };
        // A `cd` before the command says where it runs, not what.
        let command = line
            .split(['\n', ';'])
            .flat_map(|part| part.split("&&"))
            .map(|part| part.split_whitespace().collect::<Vec<_>>())
            .find(|words| words.first().is_some_and(|first| !changes_folder(first)))
            .unwrap_or_default();
        let words = name_words(&command);
        if words.is_empty() {
            self.id.clone()
        } else {
            format!("{} ({})", words.join(" "), self.id)
        }
    }

    /// How it ended; `None` while it runs.
    fn how_ended(&self) -> Option<ProcessEnd> {
        if self.could_not_start.is_some() {
            return Some(ProcessEnd::Failed);
        }
        self.ended?;
        Some(match (self.stop_by, self.exit_code) {
            (Some(StopBy::TooMuch), _) => ProcessEnd::Failed,
            (Some(_), _) => ProcessEnd::Stopped,
            (None, Some(0)) => ProcessEnd::Ok,
            (None, _) => ProcessEnd::Failed,
        })
    }

    fn state(&self) -> String {
        if let Some(why) = &self.could_not_start {
            return format!("could not start: {why}");
        }
        if self.ended.is_none() {
            return match self.moved_at_wait {
                Some(s) => format!("running (moved to the background at the wait limit of {s} s)"),
                None => "running".into(),
            };
        }
        match self.stop_by {
            Some(StopBy::Ai) => "stopped by you".into(),
            Some(StopBy::User) => "stopped by the user".into(),
            Some(StopBy::Limit) => "stopped at its time limit".into(),
            Some(StopBy::WaitLimit) => "stopped at the end of its wait".into(),
            Some(StopBy::TooMuch) => "stopped: too much output".into(),
            Some(StopBy::Galamay) => "ended when Galamay stopped".into(),
            Some(StopBy::TaskEnded) => "stopped because its task ended".into(),
            None => match self.exit_code {
                Some(c) => format!("exited with code {c}"),
                None => "ended".into(),
            },
        }
    }

    fn ran(&self, now: Instant) -> Duration {
        self.ended
            .unwrap_or(now)
            .saturating_duration_since(self.started)
    }

    /// Whether a restart is possible: it runs, or ran, in the background,
    /// and is not the line of a terminal, which is run again as a line.
    fn can_restart(&self) -> bool {
        (self.background || self.moved_at_wait.is_some()) && self.shell.is_none()
    }

    fn succeeded(&self) -> bool {
        self.ended.is_some() && self.stop_by.is_none() && self.exit_code == Some(0)
    }
}

/// Programs whose next word is a command of theirs. After any other program
/// the next word may be anything, a password too.
const TOOLS_WITH_COMMANDS: [&str; 19] = [
    "bun", "cargo", "deno", "docker", "dotnet", "git", "go", "gradle", "just", "make", "mvn",
    "node", "npm", "npx", "pnpm", "python", "python3", "uv", "yarn",
];
/// Longest of those words, in characters.
const NAME_WORD_CHARS: usize = 24;

/// Whether `word` starts a part of a line that only changes the folder.
fn changes_folder(word: &str) -> bool {
    ["cd", "pushd", "set-location"]
        .iter()
        .any(|c| word.eq_ignore_ascii_case(c))
}

/// The words of a command that a notification says: its program; after a
/// build tool also the command, and after `run` what it runs.
fn name_words<'a>(command: &[&'a str]) -> Vec<&'a str> {
    let mut words = command.iter().copied();
    let Some(program) = words.next().filter(|w| plain_word(w)) else {
        return Vec::new();
    };
    let mut name = vec![program];
    let lower = program.to_ascii_lowercase();
    let tool = lower.trim_end_matches(".exe").trim_end_matches(".cmd");
    if TOOLS_WITH_COMMANDS.contains(&tool) {
        // A word with a digit may be a number or a password.
        let mut more =
            words.map_while(|w| (plain_word(w) && !w.contains(char::is_numeric)).then_some(w));
        if let Some(command) = more.next() {
            name.push(command);
            if command == "run" {
                name.extend(more.next());
            }
        }
    }
    name
}

/// Whether `word` of a command line may be said in a notification: a short
/// name such as `npm`, `dev` or `server.js`.
fn plain_word(word: &str) -> bool {
    !word.starts_with('-')
        && word.chars().count() <= NAME_WORD_CHARS
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
        && crate::mask::mask(word).1 == 0
}

/// A background process that ended by itself and whose end the AI has not
/// been told (section 12).
#[derive(Debug, Clone)]
pub(crate) struct EndedProc {
    /// This run of it: a restart is another.
    pub n: u64,
    pub id: String,
    pub chat: String,
    /// How it ended, as a sentence goes on.
    pub how: String,
    pub at: Instant,
}

/// Writes what is typed to the standard input of a process, in order, until
/// the input closes or the program stops reading it.
/// What of `typed` the program may still read as the start of a line: all
/// after the last line end that no `\`, `` ` `` or `^` carries on.
fn unended(typed: &str) -> &str {
    let mut from = 0;
    for (i, _) in typed.match_indices('\n') {
        if !typed[..i]
            .trim_end_matches('\r')
            .ends_with(['\\', '`', '^'])
        {
            from = i + 1;
        }
    }
    &typed[from..]
}

async fn type_into(
    mut to: impl tokio::io::AsyncWrite + Unpin,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Typed>,
) {
    use tokio::io::AsyncWriteExt;
    while let Some(t) = rx.recv().await {
        let done = async {
            to.write_all(&t.bytes).await?;
            to.flush().await
        }
        .await;
        let over = t.end || done.is_err();
        let _ = t.taken.send(done);
        if over {
            break;
        }
    }
}

fn secs_text(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{s} s ({} min {} s)", s / 60, s % 60)
    } else {
        format!("{s} s ({} h {} min)", s / 3600, (s % 3600) / 60)
    }
}

/// Whether Galamay runs with administrator rights: `whoami` lists the high
/// or system integrity level; on Linux and macOS it runs as root. A check
/// that cannot be made counts as yes, so commands are refused (fail closed).
pub(crate) fn elevated() -> bool {
    #[cfg(windows)]
    {
        listed_as_high(std::env::var_os("SystemRoot"))
    }
    #[cfg(unix)]
    {
        rustix::process::geteuid().is_root()
    }
}

/// What the `whoami` of the Windows folder says; yes when it cannot be asked.
#[cfg(windows)]
fn listed_as_high(system_root: Option<std::ffi::OsString>) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Some(root) = system_root else {
        return true;
    };
    let whoami = PathBuf::from(root).join("System32").join("whoami.exe");
    let out = std::process::Command::new(whoami)
        .args(["/groups", "/fo", "csv", "/nh"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) if o.status.success() => names_a_high_level(&String::from_utf8_lossy(&o.stdout)),
        _ => true,
    }
}

/// Whether a list of groups names the high or the system integrity level.
#[cfg(windows)]
fn names_a_high_level(groups: &str) -> bool {
    groups.contains("S-1-16-12288") || groups.contains("S-1-16-16384")
}

/// Takes out of `c`'s environment the variables of `names` that are
/// Galamay's own, those of its app shell and of the app's web view.
pub(crate) fn without_own_variables(
    c: &mut std::process::Command,
    names: impl Iterator<Item = std::ffi::OsString>,
) {
    for k in names {
        let key = k.to_string_lossy().to_ascii_uppercase();
        if key.starts_with("GALAMAY_") || key.starts_with("TAURI_") || key.starts_with("WEBVIEW2_")
        {
            c.env_remove(&k);
        }
    }
}

/// The environment a program Galamay starts for the user gets: Galamay's
/// own variables left out, no colours, nothing that asks a question in a
/// console nobody sees. Commands and hooks start with the same one.
pub(crate) fn child_env(c: &mut std::process::Command) {
    crate::clean_env(c);
    without_own_variables(c, std::env::vars_os().map(|(k, _)| k));
    c.env("NO_COLOR", "1");
    c.env("GIT_TERMINAL_PROMPT", "0");
    c.env("GCM_INTERACTIVE", "never");
    c.env("PYTHONUNBUFFERED", "1");
}

/// Puts the program and everything it starts where one call ends them all:
/// a job object on Windows, a process group elsewhere. A program can leave
/// its group (`setsid` does), so there each also gets a mark in its
/// environment, which what it starts inherits; the mark is returned.
///
/// With `KillOnDrop` Windows also ends them all when Galamay itself is ended
/// or crashes, for the job is then closed.
pub(crate) fn together(cmd: &mut process_wrap::tokio::CommandWrap) -> String {
    let mark = new_mark();
    #[cfg(windows)]
    {
        use process_wrap::tokio::{CreationFlags, JobObject};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // A GUI program still shows its own windows; the flag only concerns
        // a console, which would flash up from the desktop app.
        cmd.wrap(JobObject);
        cmd.wrap(CreationFlags(CREATE_NO_WINDOW));
    }
    #[cfg(unix)]
    {
        cmd.command_mut().env(MARK, &mark);
        cmd.wrap(process_wrap::tokio::ProcessGroup::leader());
    }
    mark
}

/// [`together`] for a command that is waited for on the thread that started
/// it; [`end_together`] ends them all.
pub(crate) fn together_std(cmd: &mut process_wrap::std::CommandWrap) -> String {
    let mark = new_mark();
    #[cfg(windows)]
    {
        use process_wrap::std::{CreationFlags, JobObject};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.wrap(JobObject);
        cmd.wrap(CreationFlags(CREATE_NO_WINDOW));
    }
    #[cfg(unix)]
    {
        cmd.command_mut().env(MARK, &mark);
        cmd.wrap(process_wrap::std::ProcessGroup::leader());
    }
    mark
}

/// A name for one started command, unlike any other.
fn new_mark() -> String {
    static STARTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        wall_ms(SystemTime::now()),
        STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// Ends a program started with [`together_std`] and everything it started,
/// and waits for the first process. `ended` says that the first one had
/// ended and was waited for already.
#[cfg_attr(windows, allow(unused_variables))]
pub(crate) fn end_together(
    child: &mut dyn process_wrap::std::ChildWrapper,
    mark: &str,
    ended: bool,
) {
    #[cfg(unix)]
    end_group(Some(child.id()), ended, &mut || {
        let _ = child.start_kill();
    });
    #[cfg(not(unix))]
    let _ = child.start_kill();
    #[cfg(unix)]
    end_marked(mark);
    let _ = child.inner_mut().wait();
}

/// The variable that names the command a process belongs to.
#[cfg(unix)]
const MARK: &str = "GALAMAY_STARTED_BY";

/// Ends the process group named after `first` with `end`. `waited` says that
/// the first process has ended and was waited for: its number is then free,
/// and a process that has it now is not of this group, so nothing is ended.
#[cfg(unix)]
fn end_group(first: Option<u32>, waited: bool, end: &mut dyn FnMut()) {
    let free = || {
        first
            .and_then(|p| i32::try_from(p).ok())
            .and_then(rustix::process::Pid::from_raw)
            .is_some_and(|p| rustix::process::test_kill_process(p).is_err())
    };
    if !waited || free() {
        end();
    }
}

/// Ends every process that carries `mark`, also one started meanwhile.
#[cfg(unix)]
fn end_marked(mark: &str) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let wanted = format!("{MARK}={mark}");
    // Ends also where the list of processes cannot be read.
    for mut sys in (0..5).map_while(|_| System::new().ok()) {
        let _ = sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_environ(UpdateKind::Always),
        );
        let mut found = false;
        for p in sys.processes().values() {
            let ended = matches!(
                p.status(),
                sysinfo::ProcessStatus::Zombie | sysinfo::ProcessStatus::Dead
            );
            if !ended && p.environ().iter().any(|v| v.to_str() == Some(&wanted)) {
                found = true;
                let _ = p.kill();
            }
        }
        if !found {
            return;
        }
    }
}

/// A started program with everything it started. Dropping it ends them all
/// when `end` says so: on Linux and macOS dropping the child alone would end
/// only the first process of its group.
pub(crate) struct Together {
    child: Box<dyn process_wrap::tokio::ChildWrapper>,
    end: bool,
    #[cfg(unix)]
    mark: String,
    /// The first process, which its group is named after.
    #[cfg(unix)]
    first: Option<u32>,
}

impl Together {
    #[cfg_attr(windows, allow(unused_variables))]
    pub(crate) fn new(
        child: Box<dyn process_wrap::tokio::ChildWrapper>,
        end: bool,
        mark: String,
    ) -> Self {
        Self {
            #[cfg(unix)]
            first: child.id(),
            child,
            end,
            #[cfg(unix)]
            mark,
        }
    }

    /// The first process, to wait for it.
    pub(crate) fn child(&mut self) -> &mut dyn process_wrap::tokio::ChildWrapper {
        &mut *self.child
    }

    /// Ends the program and everything it started.
    pub(crate) fn end_all(&mut self) {
        #[cfg(unix)]
        end_group(self.first, self.child.id().is_none(), &mut || {
            let _ = self.child.start_kill();
        });
        #[cfg(not(unix))]
        let _ = self.child.start_kill();
        #[cfg(unix)]
        end_marked(&self.mark);
    }
}

impl Drop for Together {
    fn drop(&mut self) {
        if self.end {
            self.end_all();
        }
    }
}

/// How the program ended: its exit code, or 128 and the signal that ended
/// it, as a shell says it.
fn exit_code(s: std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        s.code().or_else(|| s.signal().map(|n| 128 + n))
    }
    #[cfg(not(unix))]
    s.code()
}

/// The local time and its offset from UTC, as results show it.
pub(crate) fn local_time_line() -> String {
    let z = jiff::Zoned::now();
    format!(
        "Local time: {} (UTC{})",
        z.strftime("%Y-%m-%d %H:%M:%S"),
        z.strftime("%:z")
    )
}

fn local_of(t: SystemTime) -> String {
    jiff::Timestamp::try_from(t)
        .map(|ts| {
            ts.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_default()
}

fn wall_ms(t: SystemTime) -> i64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// A listening TCP socket, and the process of Galamay's that started the
/// program that owns it, if one did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortRow {
    pub port: u16,
    pub address: String,
    pub pid: u32,
    pub name: String,
    /// The id and chat of the process of Galamay's that is, or started, the
    /// owner.
    pub owner: Option<(String, String)>,
    /// Whether the owner was started by that process, not that process.
    pub child: bool,
}

impl PortRow {
    /// `node.exe (pid 4321)`, with the name made safe to show.
    fn program_text(&self) -> String {
        format!(
            "{} (pid {})",
            clean(&self.name).replace(['\n', '\r'], " "),
            self.pid
        )
    }

    /// One line about the socket. `with_port` starts it with the port.
    fn describe(&self, with_port: bool) -> String {
        let who = match &self.owner {
            Some((id, _)) if self.child => format!("{}, started by {id}", self.program_text()),
            Some((id, _)) => format!("{}, which is {id}", self.program_text()),
            None => self.program_text(),
        };
        if with_port {
            format!("port {} on {}: {who}", self.port, self.address)
        } else {
            format!("{} on {}: {who}", self.port, self.address)
        }
    }
}

/// Where a call to `proc.run` comes from.
#[derive(Debug, Clone)]
pub(crate) struct RunContext {
    pub chat: String,
    pub label: galamay_protocol::wire::ChatLabel,
    pub tab: TabId,
    pub card_id: String,
    /// The line of a terminal this command is.
    pub shell: Option<ShellStart>,
}

/// How the wait for a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Waited {
    /// It ended.
    Ended,
    /// It still runs, in the background.
    Running,
}

#[derive(Debug, Default)]
struct State {
    next: u64,
    procs: BTreeMap<u64, Proc>,
    earlier: Vec<OpenRun>,
    settings: ProcessSettings,
    output_event: Option<Instant>,
    /// How many state files of terminals were named.
    states: u64,
    /// Galamay is quitting: nothing more is started.
    closed: bool,
}

struct Inner {
    state: Mutex<State>,
    cv: Condvar,
    shared: Arc<Shared>,
    node: Arc<Node>,
    data_dir: PathBuf,
    dir: PathBuf,
    run_tag: String,
    job_tx: Mutex<Option<mpsc::UnboundedSender<JobMsg>>>,
    /// The terminals of `proc.shell`.
    terminals: crate::terminal::Terminals,
    /// The listening sockets read last, and when.
    ports: Mutex<Option<(Instant, Vec<PortRow>)>>,
}

/// The process table (cheap to clone).
#[derive(Clone)]
pub(crate) struct Procs {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Procs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Procs").finish_non_exhaustive()
    }
}

impl Procs {
    /// Loads the settings and the commands an earlier run left open, and
    /// applies log retention. Returns a warning when the settings file
    /// could not be read.
    pub(crate) fn open(
        data_dir: &Path,
        shared: Arc<Shared>,
        node: Arc<Node>,
        elevated_override: Option<bool>,
    ) -> (Procs, Option<String>) {
        let (settings, warning) = load_settings(data_dir);
        let _ = node.set_elevated(elevated_override.unwrap_or_else(elevated));
        let dir = data_dir.join(PROCESS_LOG_FOLDER);
        let run_tag = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S").to_string();
        let mut earlier = node.open_runs(7 * 24 * 3600).unwrap_or_default();
        for o in &mut earlier {
            if o.state == "ended when Galamay stopped" {
                let _ = node.run_ended(
                    &o.task,
                    o.step,
                    RunEnd {
                        state: o.state.clone(),
                        exit_code: None,
                        ran_ms: 0,
                        stopped_by: Some("galamay".into()),
                        left_running: false,
                    },
                );
            }
        }
        let procs = Procs {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    next: 0,
                    procs: BTreeMap::new(),
                    earlier,
                    settings,
                    output_event: None,
                    states: 0,
                    closed: false,
                }),
                cv: Condvar::new(),
                shared,
                node,
                data_dir: data_dir.to_path_buf(),
                dir,
                run_tag,
                job_tx: Mutex::new(None),
                terminals: crate::terminal::Terminals::default(),
                ports: Mutex::new(None),
            }),
        };
        procs.sweep_logs();
        (procs, warning)
    }

    pub(crate) fn set_job_tx(&self, tx: mpsc::UnboundedSender<JobMsg>) {
        *held(&self.inner.job_tx) = Some(tx);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        held(&self.inner.state)
    }

    /// Waits for a change of a process, for at most `time`.
    fn nap<'a>(&self, st: MutexGuard<'a, State>, time: Duration) -> MutexGuard<'a, State> {
        self.inner
            .cv
            .wait_timeout(st, time)
            .map(|(g, _)| g)
            .unwrap_or_else(|e| e.into_inner().0)
    }

    /// Tells the card of the call that started a running command when its
    /// time is up (section 3, `Card`): for a command in the foreground the
    /// moment its wait ends or its limit, whichever is first; for one in the
    /// background its limit, if it has one.
    fn send_card_end(&self, p: &Proc) {
        if p.card_id.is_empty() || !p.running() {
            return;
        }
        let now = Instant::now();
        let ends = match (p.deadline, p.limit) {
            (Some(d), Some(l)) => Some(d.min(l)),
            (d, l) => d.or(l),
        };
        let at = ends.map(|e| {
            let left = e.saturating_duration_since(now);
            wall_ms(SystemTime::now())
                .saturating_add(i64::try_from(left.as_millis()).unwrap_or(i64::MAX / 2))
        });
        if let Some(tx) = held(&self.inner.job_tx).as_ref() {
            let _ = tx.send(JobMsg::ProcEnds {
                task: p.task.clone(),
                card_id: p.card_id.clone(),
                ends_at: at,
            });
        }
    }

    fn changed(&self, p: &Proc) {
        self.send_card_end(p);
        self.inner.cv.notify_all();
        let info = Box::new(self.info_of(p, Instant::now()));
        self.inner.shared.emit(EngineEvent::ProcessChanged { info });
        if let Some(tx) = held(&self.inner.job_tx).as_ref() {
            let _ = tx.send(JobMsg::ProcessesChanged {
                chat: p.chat.clone(),
            });
        }
    }

    // ---- settings ---------------------------------------------------------

    pub(crate) fn settings(&self) -> ProcessSettings {
        self.lock().settings
    }

    pub(crate) fn set_settings(&self, s: ProcessSettings) -> Result<ProcessSettings, String> {
        if !(60..=galamay_node::WAIT_MAX).contains(&s.max_wait_secs) {
            return Err(format!(
                "The longest wait must be from 60 to {} seconds.",
                galamay_node::WAIT_MAX
            ));
        }
        let path = self.inner.data_dir.join(PROCESS_SETTINGS_FILE);
        let tmp = self
            .inner
            .data_dir
            .join(format!("{PROCESS_SETTINGS_FILE}.tmp"));
        serde_json::to_string_pretty(&s)
            .map_err(std::io::Error::from)
            .and_then(|text| fs::write(&tmp, text))
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|e| format!("The settings could not be saved: {e}"))?;
        self.lock().settings = s;
        self.sweep_logs();
        Ok(s)
    }

    // ---- starting -----------------------------------------------------------

    /// Starts a command the node approved. Returns its number, or why it
    /// could not start (the journal row is then marked failed).
    pub(crate) fn start(&self, run: &RunStart, ctx: &RunContext) -> Result<u64, String> {
        self.begin(run, ctx, None)
    }

    /// Starts a command the node approved as a new run of the process
    /// `again`, which has ended: the same id, the same output and log, a
    /// line in both that says it started again, and a new process.
    pub(crate) fn restart(
        &self,
        again: &str,
        run: &RunStart,
        ctx: &RunContext,
    ) -> Result<u64, String> {
        self.begin(run, ctx, Some(again))
    }

    fn begin(&self, run: &RunStart, ctx: &RunContext, again: Option<&str>) -> Result<u64, String> {
        let detached;
        let n;
        let id;
        {
            let mut st = self.lock();
            // What the process being started again keeps: its id, output,
            // log and the place the AI has read to.
            let old = match again {
                Some(old_id) => {
                    let found = st.procs.values().find(|p| p.id == old_id).map(|p| p.n);
                    match found {
                        Some(k) if st.procs.get(&k).is_some_and(Proc::running) => {
                            return Err(format!("{old_id} is still running."));
                        }
                        Some(k) => st.procs.remove(&k),
                        None => return Err(format!("No process {old_id}.")),
                    }
                }
                None => None,
            };
            let refuse = |st: &mut State, old: Option<Proc>, why: String| {
                // Put it back as it was: nothing started.
                if let Some(o) = old {
                    st.procs.insert(o.n, o);
                }
                why
            };
            if st.closed {
                return Err(refuse(&mut st, old, "Galamay is quitting.".into()));
            }
            let running = st.procs.values().filter(|p| p.running()).count();
            if running >= MAX_RUNNING {
                return Err(refuse(
                    &mut st,
                    old,
                    format!(
                        "{MAX_RUNNING} processes are already running. proc.list shows yours; stop one first."
                    ),
                ));
            }
            if run.background {
                let mine = st
                    .procs
                    .values()
                    .filter(|p| p.running() && p.background && p.chat == ctx.chat)
                    .count();
                if mine >= MAX_BACKGROUND_PER_CHAT {
                    return Err(refuse(
                        &mut st,
                        old,
                        format!(
                            "{MAX_BACKGROUND_PER_CHAT} background processes of this chat are already running. proc.list shows them; stop one first."
                        ),
                    ));
                }
            }
            // Galamay holds the open end of an input, so such a process
            // cannot outlive it.
            detached = run.background && !run.input && st.settings.on_quit == OnQuit::LeaveRunning;
            st.next += 1;
            n = st.next;
            id = old
                .as_ref()
                .map_or_else(|| format!("p{n}"), |o| o.id.clone());
            let now = Instant::now();
            let header = vec![
                format!("galamay process {id}"),
                format!("command: {}", run.line),
                format!("folder: {}", galamay_node::shown_path(&run.cwd)),
                format!("started: {}", local_of(SystemTime::now())),
            ];
            let mut kept =
                old.map(|o| (o.out, o.log, o.cursor, o.news_lines, o.origin, o.restarts));
            let lines = kept.as_ref().map_or(0, |k| k.0.lines);
            let log = match kept.as_mut().and_then(|k| k.1.take()) {
                Some(mut l) => {
                    l.resume(lines + 1);
                    Some(l)
                }
                None if kept.is_some() => None,
                None => match fs::create_dir_all(&self.inner.dir) {
                    Ok(()) => Some(Log::create(
                        self.inner.dir.join(format!("{}-{id}", self.inner.run_tag)),
                        header,
                    )),
                    Err(_) => None,
                },
            };
            let limit = run.limit_secs.map(|s| now + Duration::from_secs(s));
            let max_wait = st.settings.max_wait_secs;
            let (out, cursor, news_lines, origin, restarts) = match kept {
                Some((out, _, cursor, news_lines, origin, restarts)) => {
                    (out, cursor, news_lines, origin, restarts + 1)
                }
                None => (Output::default(), 0, 0, now, 0),
            };
            let deadline = (!run.background).then(|| {
                now + Duration::from_secs(run.wait_secs.unwrap_or(FOREGROUND_WAIT).min(max_wait))
            });
            let mut entry = Proc {
                n,
                id: id.clone(),
                chat: ctx.chat.clone(),
                label: ctx.label.clone(),
                tab: ctx.tab,
                task: run.task.clone(),
                step: run.step,
                card_id: ctx.card_id.clone(),
                program: run.program.clone(),
                args: run.args.clone(),
                line: run.line.clone(),
                cwd: run.cwd.clone(),
                background: run.background,
                detached,
                pid: None,
                started: now,
                origin,
                started_wall: SystemTime::now(),
                ended: None,
                exit_code: None,
                could_not_start: None,
                stop_by: None,
                moved_at_wait: None,
                limit,
                limit_secs: run.limit_secs,
                restarts,
                deadline,
                to_background: false,
                out,
                log,
                cursor,
                news_lines,
                news_end: false,
                end_shown: false,
                control: None,
                streams_open: 0,
                input: run.input,
                stdin: None,
                unended: String::new(),
                shell: None,
                typed: ctx.shell.as_ref().map(|s| s.line.clone()),
            };
            if again.is_some() {
                let at = local_of(SystemTime::now());
                Self::add_marker(&mut entry, &format!("--- restarted at {at} ---"));
            }
            st.procs.insert(n, entry);
            Self::evict(&mut st);
        }
        match self.spawn(n, run, detached, ctx.shell.as_ref()) {
            Ok(pid) => {
                let log = {
                    let mut st = self.lock();
                    let p = st.procs.get_mut(&n);
                    p.and_then(|p| {
                        p.pid = Some(pid);
                        p.log.as_ref().map(|l| l.path().display().to_string())
                    })
                };
                let _ = self
                    .inner
                    .node
                    .run_started(&run.task, run.step, pid, log, detached);
                self.lock().procs.get(&n).into_iter().for_each(|p| {
                    let info = Box::new(self.info_of(p, Instant::now()));
                    self.inner.shared.emit(EngineEvent::ProcessStarted { info });
                    self.changed(p);
                });
                Ok(n)
            }
            Err(why) => {
                let _ = self.inner.node.run_not_started(&run.task, run.step, &why);
                let mut st = self.lock();
                st.procs.get_mut(&n).into_iter().for_each(|p| {
                    p.could_not_start = Some(why.clone());
                    p.ended = Some(Instant::now());
                    if let Some(l) = p.log.as_mut() {
                        l.footer(&format!("could not start: {why}"));
                    }
                    self.changed(p);
                });
                Err(why)
            }
        }
    }

    fn evict(st: &mut State) {
        let ended: Vec<u64> = st
            .procs
            .values()
            .filter(|p| !p.running())
            .map(|p| p.n)
            .collect();
        if ended.len() > KEEP_ENDED {
            for n in &ended[..ended.len() - KEEP_ENDED] {
                st.procs.remove(n);
            }
        }
    }

    fn spawn(
        &self,
        n: u64,
        run: &RunStart,
        detached: bool,
        shell: Option<&ShellStart>,
    ) -> Result<u32, String> {
        use process_wrap::tokio::{CommandWrap, KillOnDrop};
        use std::process::Stdio;

        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| "Galamay's engine is not running.".to_string())?;
        let _guard = handle.enter();
        let raw = if detached {
            let path = self
                .inner
                .dir
                .join(format!("{}-p{n}.out", self.inner.run_tag));
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| format!("its output file could not be created ({e})"))?;
            Some((path, f))
        } else {
            None
        };
        if let Some(s) = shell {
            crate::terminal::make_state_file(&s.state)
                .map_err(|e| format!("the terminal's state file could not be created ({e})"))?;
        }
        let mut gave = Vars::new();
        let mut cmd = CommandWrap::with_new(&run.program, |c| {
            match shell {
                Some(s) => {
                    c.args(&s.args);
                    // PowerShell cannot work in a folder named with the
                    // `\\?\` prefix.
                    c.current_dir(galamay_node::shown_path(&run.cwd));
                }
                None => {
                    c.args(&run.args);
                    c.current_dir(&run.cwd);
                }
            }
            c.stdin(if run.input {
                Stdio::piped()
            } else {
                Stdio::null()
            });
            child_env(c.as_std_mut());
            if let Some(s) = shell {
                gave = s.prepare(c.as_std_mut());
            }
        });
        match &raw {
            Some((path, f)) => {
                let again = || {
                    galamay_node::fault::at("procs.clone_output", path).and_then(|()| f.try_clone())
                };
                let out =
                    again().map_err(|e| format!("its output file could not be opened ({e})"))?;
                let err =
                    again().map_err(|e| format!("its output file could not be opened ({e})"))?;
                cmd.command_mut().stdout(Stdio::from(out));
                cmd.command_mut().stderr(Stdio::from(err));
            }
            None => {
                cmd.command_mut().stdout(Stdio::piped());
                cmd.command_mut().stderr(Stdio::piped());
            }
        }
        let mark = together(&mut cmd);
        if !detached {
            cmd.wrap(KillOnDrop);
        }
        let mut child = cmd.spawn().map_err(|e| {
            if let Some(s) = shell {
                let _ = fs::remove_file(&s.state);
            }
            e.to_string()
        })?;
        let pid = child.id().unwrap_or(0);
        let stdin = child.stdin().take().map(|w| {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            handle.spawn(type_into(w, rx));
            tx
        });
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut streams = 0;
        match raw {
            Some((path, _)) => {
                streams = 1;
                let me = self.clone();
                handle.spawn(async move { me.tail_file(n, path).await });
            }
            None => {
                child.stdout().take().into_iter().for_each(|out| {
                    streams += 1;
                    let me = self.clone();
                    handle.spawn(async move { me.read_stream(n, false, out).await });
                });
                child.stderr().take().into_iter().for_each(|err| {
                    streams += 1;
                    let me = self.clone();
                    handle.spawn(async move { me.read_stream(n, true, err).await });
                });
            }
        }
        {
            let mut st = self.lock();
            let closed = st.closed;
            st.procs.get_mut(&n).into_iter().for_each(|p| {
                p.take_hold(tx.clone(), closed);
                p.streams_open = streams;
                p.stdin = stdin.clone();
                if let Some(s) = shell {
                    self.inner.terminals.began(s, &p.id, &run.cwd);
                    p.shell = Some((s.clone(), gave.clone()));
                }
            });
        }
        let program = Together::new(child, !detached, mark);
        let me = self.clone();
        handle.spawn(async move { me.supervise(n, program, rx).await });
        Ok(pid)
    }

    // ---- output -------------------------------------------------------------

    /// Adds one line of Galamay's own to the output and the log, such as
    /// the one that says a process started again.
    fn add_marker(p: &mut Proc, text: &str) {
        let now = Instant::now();
        let tenths = u64::try_from(now.saturating_duration_since(p.origin).as_millis() / 100)
            .unwrap_or(u64::MAX);
        p.out.lines += 1;
        let e = Entry {
            n: p.out.lines,
            err: false,
            tenths,
            text: text.to_string(),
            cont: false,
        };
        if let Some(l) = p.log.as_mut() {
            l.write(&e);
        }
        p.out.push(e);
    }

    fn add_lines(&self, n: u64, err: bool, lines: Vec<(String, bool)>, bytes: u64) {
        if lines.is_empty() && bytes == 0 {
            return;
        }
        let mut st = self.lock();
        let emit_output = {
            let Some(p) = st.procs.get_mut(&n) else {
                return;
            };
            let now = Instant::now();
            p.out.bytes += bytes;
            let tenths = u64::try_from(now.saturating_duration_since(p.origin).as_millis() / 100)
                .unwrap_or(u64::MAX);
            for (text, cont) in lines {
                p.out.lines += 1;
                let e = Entry {
                    n: p.out.lines,
                    err,
                    tenths,
                    text,
                    cont,
                };
                if let Some(l) = p.log.as_mut() {
                    l.write(&e);
                }
                p.out.push(e);
                p.out.last_at = Some(now);
            }
            if p.out.bytes > OUTPUT_CAP && p.stop_by.is_none() && p.running() {
                p.stop_by = Some(StopBy::TooMuch);
                if let Some(c) = &p.control {
                    let _ = c.send(Control::Kill);
                }
            }
            (p.id.clone(), p.out.lines)
        };
        let now = Instant::now();
        let due = st
            .output_event
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(250));
        if due {
            st.output_event = Some(now);
        }
        drop(st);
        self.inner.cv.notify_all();
        if due {
            self.inner.shared.emit(EngineEvent::ProcessOutput {
                id: emit_output.0,
                lines: emit_output.1,
            });
        }
    }

    fn stream_closed(&self, n: u64) {
        let mut st = self.lock();
        if let Some(p) = st.procs.get_mut(&n) {
            p.streams_open = p.streams_open.saturating_sub(1);
        }
        drop(st);
        self.inner.cv.notify_all();
    }

    async fn read_stream<R: tokio::io::AsyncRead + Unpin>(&self, n: u64, err: bool, mut r: R) {
        use tokio::io::AsyncReadExt;
        let mut dec = Decoder::default();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let read = if dec.has_partial() {
                match tokio::time::timeout(PARTIAL_AFTER, r.read(&mut buf)).await {
                    Ok(r) => r,
                    Err(_) => {
                        let lines = dec.flush(false);
                        self.add_lines(n, err, lines, 0);
                        continue;
                    }
                }
            } else {
                r.read(&mut buf).await
            };
            match read {
                Ok(0) | Err(_) => break,
                Ok(k) => {
                    let lines = dec.feed(&buf[..k]);
                    self.add_lines(n, err, lines, k as u64);
                }
            }
        }
        let lines = dec.flush(true);
        self.add_lines(n, err, lines, 0);
        self.stream_closed(n);
    }

    /// Follows the output file of a process that writes to it directly.
    async fn tail_file(&self, n: u64, path: PathBuf) {
        use std::io::Read;
        let mut dec = Decoder::default();
        let mut offset = 0u64;
        let mut quiet_since = Instant::now();
        loop {
            let ended = {
                let st = self.lock();
                // Galamay quits and leaves it running.
                if st.closed {
                    return;
                }
                st.procs.get(&n).is_none_or(|p| !p.running())
            };
            let mut got = 0usize;
            if let Ok(mut f) = open_at(&path, offset) {
                let mut buf = vec![0u8; 256 * 1024];
                while let Ok(k) =
                    galamay_node::fault::at("procs.tail", &path).and_then(|()| f.read(&mut buf))
                {
                    if k == 0 {
                        break;
                    }
                    offset += k as u64;
                    got += k;
                    let lines = dec.feed(&buf[..k]);
                    self.add_lines(n, false, lines, k as u64);
                }
            }
            if got > 0 {
                quiet_since = Instant::now();
            } else if dec.has_partial() && quiet_since.elapsed() >= PARTIAL_AFTER {
                let lines = dec.flush(false);
                self.add_lines(n, false, lines, 0);
            }
            if ended && got == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let lines = dec.flush(true);
        self.add_lines(n, false, lines, 0);
        self.stream_closed(n);
    }

    /// Waits for the process to end, ends what it left in its job, and
    /// records the end.
    async fn supervise(
        &self,
        n: u64,
        mut program: Together,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<Control>,
    ) {
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        let status = loop {
            tokio::select! {
                s = program.child.inner_mut().wait() => break s.ok(),
                c = rx.recv() => {
                    match c {
                        Some(_) => program.end_all(),
                        // Galamay quits and leaves it running.
                        None => return,
                    }
                }
                _ = tick.tick() => {
                    let kill = {
                        let mut st = self.lock();
                        match st.procs.get_mut(&n) {
                            Some(p) if p.stop_by.is_none() && p.limit.is_some_and(|l| Instant::now() >= l) => {
                                p.stop_by = Some(StopBy::Limit);
                                true
                            }
                            _ => false,
                        }
                    };
                    if kill {
                        program.end_all();
                    }
                }
            }
        };
        let code = status.and_then(exit_code).map(i64::from);
        // The first process exited: give what it left a moment, then end
        // everything still in its job, so the output closes.
        let grace = tokio::time::Instant::now() + LEFTOVER_GRACE;
        loop {
            let open = self.lock().procs.get(&n).map_or(0, |p| p.streams_open);
            if open == 0 || tokio::time::Instant::now() >= grace {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        program.end_all();
        self.wait_read(n, true).await;
        drop(program);
        self.finish(n, code);
        // A detached process's file is read to its end once more.
        let detached = self.lock().procs.get(&n).is_some_and(|p| p.detached);
        if detached {
            self.wait_read(n, false).await;
        }
    }

    /// Waits, at most five seconds, until what the process wrote has been
    /// read. With `not_left_running`, a process left running (whose file is
    /// followed, not ended) is not waited for.
    async fn wait_read(&self, n: u64, not_left_running: bool) {
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let (open, detached) = self
                .lock()
                .procs
                .get(&n)
                .map_or((0, false), |p| (p.streams_open, p.detached));
            if open == 0 || (not_left_running && detached) || tokio::time::Instant::now() >= until {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn finish(&self, n: u64, code: Option<i64>) {
        // Before the process counts as ended: whoever waits for it then
        // reads where its terminal is.
        let line = self
            .lock()
            .procs
            .get(&n)
            .filter(|p| p.running())
            .and_then(|p| p.shell.clone());
        if let Some((start, gave)) = line {
            self.inner.terminals.ended(&start, &gave);
        }
        let (task, step, end, notice) = {
            let mut st = self.lock();
            let Some(p) = st.procs.get_mut(&n) else {
                return;
            };
            if p.ended.is_some() {
                return;
            }
            let now = Instant::now();
            p.ended = Some(now);
            p.control = None;
            p.stdin = None;
            if let Some((start, gave)) = p.shell.as_mut() {
                // They can hold passwords and keys, and are not needed again.
                gave.clear();
                start.env = None;
            }
            if p.stop_by.is_none() {
                p.exit_code = code;
            }
            // The log, the journal and a notification are read by people.
            let state = state_for_user(&p.state());
            let ran = p.ran(now);
            if let Some(l) = p.log.as_mut() {
                l.footer(&format!("{state} after {:.1} s", ran.as_secs_f64()));
            }
            // News only of a background program that failed: the AI has the
            // result of one it waited for, and a stop is no failure.
            let failed = p.background && p.how_ended() == Some(ProcessEnd::Failed);
            let notice = failed.then(|| {
                let name = p.news_name();
                let what = match p.stop_by {
                    Some(StopBy::TooMuch) => format!("{name} was stopped: too much output."),
                    _ => format!("{name} {state}."),
                };
                (name, what)
            });
            (
                p.task.clone(),
                p.step,
                RunEnd {
                    state,
                    exit_code: p.exit_code,
                    ran_ms: ms(ran),
                    stopped_by: p.stop_by.map(|s| s.who().to_string()),
                    left_running: false,
                },
                notice.map(|(name, what)| (p.id.clone(), name, what)),
            )
        };
        let card_id = self
            .lock()
            .procs
            .get(&n)
            .map(|p| p.card_id.clone())
            .unwrap_or_default();
        if !card_id.is_empty() {
            if let Some(tx) = held(&self.inner.job_tx).as_ref() {
                let _ = tx.send(JobMsg::ProcessEnded {
                    task: task.clone(),
                    card_id,
                });
            }
        }
        let node = self.inner.node.clone();
        std::thread::spawn(move || {
            let _ = node.run_ended(&task, step, end);
        });
        if let Some((id, name, what)) = notice {
            self.inner
                .shared
                .emit(EngineEvent::ProcessNotice { id, name, what });
        }
        let st = self.lock();
        st.procs.get(&n).into_iter().for_each(|p| self.changed(p));
    }

    // ---- waiting ----------------------------------------------------------

    /// Waits for a command just started, as `proc.run` says: a command in
    /// the foreground until it ends or its wait is over, one started in the
    /// background until a line holds `until`, it ends, or its first wait
    /// is over. A set `stop` (the task ended) stops it.
    pub(crate) fn wait_run(
        &self,
        n: u64,
        until: Option<&str>,
        first_wait: Option<u64>,
        stop_at_limit: bool,
        stop: &AtomicBool,
    ) -> Waited {
        let start = Instant::now();
        let mut st = self.lock();
        let background = st.procs.get(&n).is_some_and(|p| p.background);
        let bg_deadline = start + Duration::from_secs(first_wait.unwrap_or(BACKGROUND_WAIT));
        let mut seen = 0u64;
        let mut stopping_since: Option<Instant> = None;
        loop {
            let Some(p) = st.procs.get_mut(&n) else {
                return Waited::Ended;
            };
            if !p.running() {
                return Waited::Ended;
            }
            let now = Instant::now();
            if stop.load(Ordering::SeqCst) && stopping_since.is_none() {
                // A background process outlives its task (the user's Stop
                // and undo stop it on their own); a command waited for in
                // the foreground ends with the step.
                if background {
                    return Waited::Running;
                }
                p.stop_by.get_or_insert(StopBy::TaskEnded);
                if let Some(c) = &p.control {
                    let _ = c.send(Control::Kill);
                }
                stopping_since = Some(now);
            }
            if stopping_since
                .is_some_and(|s| now.saturating_duration_since(s) > Duration::from_secs(10))
            {
                return Waited::Ended;
            }
            if stopping_since.is_none() {
                if let Some(text) = until {
                    let lines = p.out.range(seen + 1, u64::MAX);
                    if lines.iter().any(|e| e.text.contains(text)) {
                        if !background {
                            p.background = true;
                            p.deadline = None;
                        }
                        return Waited::Running;
                    }
                    seen = p.out.lines;
                }
                if background {
                    if now >= bg_deadline {
                        return Waited::Running;
                    }
                } else if p.to_background {
                    p.background = true;
                    p.deadline = None;
                    drop(st);
                    self.notify_changed(n);
                    return Waited::Running;
                } else if p.deadline.is_some_and(|d| now >= d) {
                    let waited = now.saturating_duration_since(p.started).as_secs();
                    if stop_at_limit {
                        p.stop_by = Some(StopBy::WaitLimit);
                        if let Some(c) = &p.control {
                            let _ = c.send(Control::Kill);
                        }
                        stopping_since = Some(now);
                    } else {
                        p.background = true;
                        p.deadline = None;
                        p.moved_at_wait = Some(waited);
                        drop(st);
                        self.notify_changed(n);
                        return Waited::Running;
                    }
                }
            }
            st = self.nap(st, Duration::from_millis(200));
        }
    }

    fn notify_changed(&self, n: u64) {
        let st = self.lock();
        if let Some(p) = st.procs.get(&n) {
            self.changed(p);
        }
    }

    /// The `proc.run` result for a command, after its wait.
    pub(crate) fn run_result(&self, n: u64, home: Option<&Path>) -> (bool, String) {
        let mut st = self.lock();
        if let Some(p) = st.procs.get_mut(&n)
            && !p.running()
        {
            p.end_shown = true;
        }
        let Some(p) = st.procs.get(&n) else {
            return (false, "The process is no longer known.".into());
        };
        let now = Instant::now();
        let mut body = self.timer_lines(p, now, home);
        let total = p.out.chars;
        let mut text = String::new();
        let head: Vec<&Entry> = p.out.head.iter().collect();
        let tail: Vec<&Entry> = p.out.tail.iter().collect();
        let mut first = String::new();
        let mut first_last = 0u64;
        for e in &head {
            if first.chars().count() + e.text.chars().count() + 1 > EXCERPT_HEAD {
                break;
            }
            first.push_str(&e.text);
            first.push('\n');
            first_last = e.n;
        }
        let mut last: Vec<&str> = Vec::new();
        let mut last_chars = 0usize;
        let mut last_first = u64::MAX;
        for e in tail.iter().rev() {
            if e.n <= first_last {
                break;
            }
            let k = e.text.chars().count() + 1;
            if last_chars + k > EXCERPT_TAIL {
                break;
            }
            last_chars += k;
            last.push(&e.text);
            last_first = e.n;
        }
        last.reverse();
        text.push_str(&first);
        let left_out = p
            .out
            .lines
            .saturating_sub(first_last)
            .saturating_sub(last.len() as u64);
        if left_out > 0 && last_first != u64::MAX {
            text.push_str(&format!(
                "… {left_out} lines left out; proc.read {} reads them …\n",
                p.id
            ));
        } else if left_out > 0 {
            text.push_str(&format!(
                "… {left_out} more lines; proc.read {} reads them …\n",
                p.id
            ));
        }
        for l in last {
            text.push_str(l);
            text.push('\n');
        }
        body.push_str(&format!(
            "output: {} characters in {} lines{}\n\n",
            thousands(total),
            thousands(p.out.lines),
            if p.out.lines > 0 {
                format!(", log lines 1 to {} (proc.read {})", p.out.lines, p.id)
            } else {
                String::new()
            }
        ));
        body.push_str(&text);
        (p.succeeded(), cut_body(body))
    }

    /// The detail of the card of the command started from `card_id`: how
    /// it ended (or that it runs on), then the last lines of its output.
    pub(crate) fn card_text(&self, card_id: &str) -> Option<String> {
        let st = self.lock();
        let p = st
            .procs
            .values()
            .rev()
            .find(|p| !card_id.is_empty() && p.card_id == card_id)?;
        let secs = p.ran(Instant::now()).as_secs();
        let mut text = if let Some(why) = &p.could_not_start {
            format!("Could not start: {why}")
        } else if p.ended.is_none() {
            format!("Running in the background as {}.", p.id)
        } else {
            match p.stop_by {
                Some(StopBy::User) => format!("Stopped by you after {secs} s."),
                Some(StopBy::Limit) => format!("Stopped at its time limit after {secs} s."),
                Some(StopBy::Ai) => format!("Stopped by the AI after {secs} s."),
                Some(StopBy::WaitLimit) => {
                    format!("Stopped at the end of its wait after {secs} s.")
                }
                Some(StopBy::TooMuch) => {
                    format!("Stopped for too much output after {secs} s.")
                }
                Some(StopBy::Galamay) => format!("Ended when Galamay stopped, after {secs} s."),
                Some(StopBy::TaskEnded) => {
                    format!("Stopped because its task ended, after {secs} s.")
                }
                None => match p.exit_code {
                    Some(c) => format!("Exit code {c} after {secs} s."),
                    None => format!("Ended after {secs} s."),
                },
            }
        };
        let mut last: Vec<&str> = Vec::new();
        let mut used = 0usize;
        for e in p.out.tail.iter().rev() {
            let k = e.text.chars().count() + 1;
            if used + k > CARD_TAIL_CHARS {
                break;
            }
            used += k;
            last.push(&e.text);
        }
        if !last.is_empty() {
            text.push('\n');
            for l in last.iter().rev() {
                text.push('\n');
                text.push_str(l);
            }
        }
        Some(text)
    }

    fn timer_lines(&self, p: &Proc, now: Instant, home: Option<&Path>) -> String {
        let folder = galamay_node::shown_path(&p.cwd);
        let folder = match home {
            Some(h) => galamay_node::home_as_tilde(&folder, h),
            None => folder,
        };
        let mut s = format!(
            "process: {}\ncommand: {}\nfolder: {}\nstate: {}\nstarted: {} local time\n",
            p.id,
            p.short_command(300),
            clean(&folder),
            p.state(),
            local_of(p.started_wall),
        );
        let ran = p.ran(now);
        if p.running() {
            s.push_str(&format!("running for: {}\n", secs_text(ran)));
        } else {
            s.push_str(&format!("ran for: {}\n", secs_text(ran)));
        }
        match p.out.last_at {
            Some(t) => s.push_str(&format!(
                "last output: {} ago\n",
                secs_text(now.saturating_duration_since(t))
            )),
            None => s.push_str("last output: no output yet\n"),
        }
        match p.limit {
            Some(l) if p.running() => s.push_str(&format!(
                "time limit: {} left\n",
                secs_text(l.saturating_duration_since(now))
            )),
            _ => s.push_str("time limit: none\n"),
        }
        if let Some(problem) = p.log.as_ref().and_then(|l| l.problem.as_ref()) {
            s.push_str(&format!("log: {problem}\n"));
        }
        s
    }

    // ---- the AI's calls ---------------------------------------------------

    fn find<'a>(st: &'a mut State, id: &str, chat: &str) -> Result<&'a mut Proc, String> {
        let restarted = !st.earlier.is_empty();
        match st.procs.values_mut().find(|p| p.id == id) {
            Some(p) if p.chat == chat => Ok(p),
            Some(_) => Err(format!(
                "{id} is not a process of this chat. proc.list shows yours."
            )),
            None => Err(if restarted {
                format!(
                    "No process {id} in this chat. Galamay restarted since processes of earlier runs were started; proc.list shows what is known."
                )
            } else {
                format!("No process {id} in this chat. proc.list shows yours.")
            }),
        }
    }

    /// `proc.stop`.
    pub(crate) fn ai_stop(
        &self,
        id: &str,
        chat: &str,
        home: Option<&Path>,
    ) -> Result<String, String> {
        let n = {
            let mut st = self.lock();
            let p = Self::find(&mut st, id, chat)?;
            if p.running() {
                p.stop_by.get_or_insert(StopBy::Ai);
                if let Some(c) = &p.control {
                    let _ = c.send(Control::Kill);
                }
            }
            p.n
        };
        self.wait_ended(n, Duration::from_secs(5));
        let st = self.lock();
        let p = st.procs.get(&n).ok_or_else(no_longer_known)?;
        Ok(cut_body(self.timer_lines(p, Instant::now(), home)))
    }

    /// What a restart of the process `id` runs: the program, arguments and
    /// folder it was started with, as a `proc.run` call with the id `call_id`
    /// for the node to check as it checks any command. `chat` is the chat
    /// that asks; the user's own restart gives none.
    pub(crate) fn restart_request(
        &self,
        id: &str,
        chat: Option<&str>,
        call_id: &str,
    ) -> Result<galamay_node::Request, String> {
        let st = self.lock();
        let p = st
            .procs
            .values()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("No process {id}. proc.list shows what is known."))?;
        if chat.is_some_and(|c| c != p.chat) {
            return Err(format!(
                "{id} is not a process of this chat. proc.list shows yours."
            ));
        }
        if p.shell.is_some() {
            return Err(format!(
                "{id} is a line of a terminal. Run the line again with proc.shell."
            ));
        }
        if !p.can_restart() {
            return Err(format!(
                "{id} did not run in the background, so it is not restarted. Run its command again with proc.run."
            ));
        }
        let mut args = serde_json::Map::new();
        args.insert(
            "program".into(),
            serde_json::Value::String(galamay_node::shown_path(&p.program)),
        );
        args.insert(
            "args".into(),
            serde_json::Value::Array(
                p.args
                    .iter()
                    .map(|a| serde_json::Value::String(a.clone()))
                    .collect(),
            ),
        );
        args.insert(
            "cwd".into(),
            serde_json::Value::String(galamay_node::shown_path(&p.cwd)),
        );
        args.insert("background".into(), serde_json::Value::Bool(true));
        if p.input {
            args.insert("input".into(), serde_json::Value::Bool(true));
        }
        if let Some(l) = p.limit_secs {
            args.insert(
                "limit_secs".into(),
                serde_json::Value::from(l.clamp(RESTART_LIMIT_MIN, RESTART_LIMIT_MAX)),
            );
        }
        Ok(galamay_node::Request::new(
            call_id,
            "proc.run",
            serde_json::Value::Object(args),
        ))
    }

    /// The user's Restart of a process in the desktop app: the node checks
    /// the command as it checks the AI's (commands on for the folder, the
    /// program, links and so on), the click is the approval, and the journal
    /// gets a new row in the process's task. Stops the process if it runs,
    /// then starts it again as the same process.
    pub(crate) fn restart_by_user(&self, id: &str) -> Result<(), String> {
        let (task, ctx) = {
            let st = self.lock();
            let p = st
                .procs
                .values()
                .find(|p| p.id == id)
                .ok_or_else(|| format!("No process {id}."))?;
            (
                p.task.clone(),
                RunContext {
                    chat: p.chat.clone(),
                    label: p.label.clone(),
                    tab: p.tab,
                    card_id: String::new(),
                    shell: None,
                },
            )
        };
        let call_id = format!("restart-{id}");
        let req = self.restart_request(id, None, &call_id)?;
        let (outcome, start) = galamay_node::fault::at("procs.user_run", &self.inner.data_dir)
            .map_err(|e| galamay_node::NodeError::Database(e.to_string()))
            .and_then(|()| self.inner.node.execute_run_by_user(&task, &req))
            .map_err(|e| e.to_string())?;
        let Some(start) = start else {
            return Err(outcome.body);
        };
        match self
            .stop_for_restart(id, true)
            .and_then(|()| self.restart(id, &start, &ctx))
        {
            Ok(_) => Ok(()),
            Err(why) => {
                let _ = self
                    .inner
                    .node
                    .run_not_started(&start.task, start.step, &why);
                Err(why)
            }
        }
    }

    /// Every TCP socket that listens, with the process of Galamay's that
    /// started its owner, when there is one: `(id, chat)` of the process.
    /// The system is read at most every 2 seconds.
    pub(crate) fn all_ports(&self) -> Vec<PortRow> {
        const FRESH: Duration = Duration::from_secs(2);
        if let Some((at, rows)) = held(&self.inner.ports).as_ref() {
            if at.elapsed() < FRESH {
                return rows.clone();
            }
        }
        let roots: Vec<(String, String, u32)> = {
            let st = self.lock();
            st.procs
                .values()
                .filter(|p| p.running())
                .filter_map(|p| p.pid.map(|pid| (p.id.clone(), p.chat.clone(), pid)))
                .collect()
        };
        let sockets = crate::ports::listening();
        let tree = if roots.is_empty() {
            crate::ports::Tree::default()
        } else {
            crate::ports::Tree::read()
        };
        let rows: Vec<PortRow> = sockets
            .into_iter()
            .map(|s| {
                let owner = roots
                    .iter()
                    .find(|(_, _, root)| s.pid == *root || tree.within(s.pid, *root))
                    .map(|(id, chat, _)| (id.clone(), chat.clone()));
                let child = roots.iter().any(|(id, _, root)| {
                    owner.as_ref().is_some_and(|(o, _)| o == id) && s.pid != *root
                });
                PortRow {
                    port: s.port,
                    address: s.address,
                    pid: s.pid,
                    name: s.name,
                    owner,
                    child,
                }
            })
            .collect();
        *held(&self.inner.ports) = Some((Instant::now(), rows.clone()));
        rows
    }

    /// The listening sockets that belong to a process of Galamay's.
    fn owned_ports(&self) -> Vec<PortRow> {
        if !self.lock().procs.values().any(Proc::running) {
            return Vec::new();
        }
        self.all_ports()
            .into_iter()
            .filter(|r| r.owner.is_some())
            .collect()
    }

    /// `proc.ports`: the TCP ports this chat's processes listen on, or, with
    /// `stop`, stops the process of this chat that holds that port. A port a
    /// process of another chat or another program holds is only reported:
    /// `Err` is the refusal, and nothing is stopped for it.
    pub(crate) fn ai_ports(
        &self,
        chat: &str,
        stop: Option<u16>,
        home: Option<&Path>,
    ) -> Result<String, String> {
        // A stop reads the system anew.
        if stop.is_some() {
            *held(&self.inner.ports) = None;
        }
        let rows = self.all_ports();
        self.ports_told(&rows, chat, stop, home)
    }

    /// What `proc.ports` says and does, given the sockets that listen.
    fn ports_told(
        &self,
        rows: &[PortRow],
        chat: &str,
        stop: Option<u16>,
        home: Option<&Path>,
    ) -> Result<String, String> {
        let Some(port) = stop else {
            let mine: Vec<&PortRow> = rows
                .iter()
                .filter(|r| r.owner.as_ref().is_some_and(|(_, c)| c == chat))
                .collect();
            if mine.is_empty() {
                return Ok("None of your processes listens on a TCP port.".into());
            }
            let mut s = String::from("TCP ports your processes listen on:\n");
            for r in mine {
                s.push_str(&r.describe(true));
                s.push('\n');
            }
            return Ok(cut_body(s));
        };
        let there: Vec<&PortRow> = rows.iter().filter(|r| r.port == port).collect();
        if there.is_empty() {
            return Ok(format!("Nothing listens on TCP port {port}."));
        }
        let mut own: Vec<&PortRow> = Vec::new();
        let mut others: Vec<String> = Vec::new();
        for r in &there {
            match &r.owner {
                Some((_, c)) if c == chat => own.push(r),
                Some((id, _)) => others.push(format!(
                    "held by {}, which belongs to another chat ({id})",
                    r.program_text()
                )),
                None => others.push(format!("held by another program: {}", r.program_text())),
            }
        }
        if own.is_empty() {
            let mut s = format!("Port {port} was not stopped: it is ");
            s.push_str(&others.join("; "));
            s.push_str(". Galamay stops only processes of this chat that it started, and what they started.");
            return Err(s);
        }
        let mut ids: Vec<String> = own
            .iter()
            .filter_map(|r| r.owner.as_ref().map(|(id, _)| id.clone()))
            .collect();
        ids.sort();
        ids.dedup();
        let mut out = String::new();
        for r in &own {
            out.push_str(&format!("Port {port} was held by {}.\n", r.describe(false)));
        }
        ids.iter()
            .try_fold(out, |mut out, id| {
                self.ai_stop(id, chat, home).map(|told| {
                    out.push_str(&told);
                    out.push('\n');
                    out
                })
            })
            .map(|mut out| {
                for o in &others {
                    out.push_str(&format!("Port {port} is also {o}; it was left alone.\n"));
                }
                cut_body(out)
            })
    }

    /// Stops the process `id` for a restart, and waits for it to end. A
    /// process that has ended is left as it is.
    pub(crate) fn stop_for_restart(&self, id: &str, by_user: bool) -> Result<(), String> {
        let n = {
            let mut st = self.lock();
            let p = st
                .procs
                .values_mut()
                .find(|p| p.id == id)
                .ok_or_else(|| format!("No process {id}."))?;
            if p.running() {
                p.stop_by
                    .get_or_insert(if by_user { StopBy::User } else { StopBy::Ai });
                if let Some(c) = &p.control {
                    let _ = c.send(Control::Kill);
                }
            }
            p.n
        };
        self.wait_ended(n, Duration::from_secs(5));
        if self.lock().procs.get(&n).is_some_and(Proc::running) {
            return Err(format!(
                "{id} did not stop in 5 seconds, so it was not started again."
            ));
        }
        Ok(())
    }

    fn wait_ended(&self, n: u64, max: Duration) {
        let until = Instant::now() + max;
        let mut st = self.lock();
        while st.procs.get(&n).is_some_and(Proc::running) && Instant::now() < until {
            st = self.nap(st, Duration::from_millis(100));
        }
    }

    /// `proc.list`.
    pub(crate) fn ai_list(&self, chat: &str, home: Option<&Path>) -> String {
        let mut st = self.lock();
        let mut shown = Vec::new();
        let now = Instant::now();
        let mut mine: Vec<&Proc> = st.procs.values().filter(|p| p.chat == chat).collect();
        mine.sort_by_key(|p| (!p.running(), std::cmp::Reverse(p.n)));
        let mut out = String::new();
        if mine.is_empty() {
            out.push_str("No processes in this chat.\n");
        }
        let mut ended = 0;
        for p in mine {
            if !p.running() {
                ended += 1;
                if ended > 8 {
                    continue;
                }
                shown.push(p.n);
            }
            out.push_str(&self.timer_lines(p, now, home));
            out.push_str(&format!(
                "output: {} lines, {} not read yet\n\n",
                thousands(p.out.lines),
                thousands(p.out.lines.saturating_sub(p.cursor))
            ));
        }
        if !st.earlier.is_empty() {
            out.push_str(&format!(
                "{} commands of earlier runs of Galamay are listed in the Galamay app.\n",
                st.earlier.len()
            ));
        }
        for p in st.procs.values_mut().filter(|p| shown.contains(&p.n)) {
            p.end_shown = true;
        }
        cut_body(out)
    }

    /// `proc.read`. Returns the body and whether it returned output.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ai_read(
        &self,
        id: &str,
        chat: &str,
        form: &ReadForm,
        wait_secs: u64,
        until: Option<&str>,
        stop: &AtomicBool,
        home: Option<&Path>,
    ) -> Result<(String, bool), String> {
        let n = {
            let mut st = self.lock();
            Self::find(&mut st, id, chat)?.n
        };
        if wait_secs > 0 {
            let max = self.settings().max_wait_secs;
            let until_at = Instant::now() + Duration::from_secs(wait_secs.min(max));
            let mut st = self.lock();
            while let Some(p) = st.procs.get(&n) {
                if !p.running() || stop.load(Ordering::SeqCst) || Instant::now() >= until_at {
                    break;
                }
                let new = p.out.range(p.cursor + 1, u64::MAX);
                let hit = match until {
                    Some(t) => new.iter().any(|e| e.text.contains(t)),
                    None => !new.is_empty(),
                };
                if hit {
                    break;
                }
                st = self.nap(st, Duration::from_millis(200));
            }
        }
        let mut st = self.lock();
        let p = st.procs.get_mut(&n).ok_or_else(no_longer_known)?;
        let now = Instant::now();
        let mut body = self.timer_lines(p, now, home);
        let total = p.out.lines;
        let (from, count, budget, moves) = match form {
            ReadForm::New => (
                p.cursor + 1,
                galamay_node::PROC_READ_LINES_MAX,
                READ_CHARS_NEW,
                true,
            ),
            ReadForm::Tail(k) => (
                total.saturating_sub(*k).saturating_add(1).max(1),
                *k,
                READ_CHARS,
                true,
            ),
            ReadForm::Range { line, lines } => (*line, *lines, READ_CHARS, false),
            ReadForm::Search { .. } => (0, 0, READ_CHARS, false),
        };
        let mut lines: Vec<String> = Vec::new();
        let mut used = 0usize;
        let mut last = from.saturating_sub(1);
        let mut gap = None;
        if let ReadForm::Search {
            text,
            ignore_case,
            line,
        } = form
        {
            let needle = if *ignore_case {
                text.to_lowercase()
            } else {
                text.clone()
            };
            let mut next = None;
            let mut scanned_to = *line;
            let mut visit = |e: Entry, read: u64| -> bool {
                scanned_to = e.n;
                let hay = if *ignore_case {
                    e.text.to_lowercase()
                } else {
                    e.text.clone()
                };
                if hay.contains(&needle) {
                    let s = e.shown();
                    if lines.len() >= SEARCH_MATCHES || used + s.chars().count() + 1 > READ_CHARS {
                        next = Some(e.n);
                        return false;
                    }
                    used += s.chars().count() + 1;
                    lines.push(s);
                }
                if read > SEARCH_BYTES {
                    next = Some(e.n + 1);
                    return false;
                }
                true
            };
            let from_log = p
                .log
                .as_ref()
                .is_some_and(|l| l.problem.is_none() && l.scan(*line, &mut visit));
            if !from_log {
                for e in p.out.range(*line, u64::MAX) {
                    if !visit(e, 0) {
                        break;
                    }
                }
                if *line < p.out.tail.front().map_or(1, |e| e.n) && p.out.lines > 0 {
                    gap = Some("Older lines are not kept (the log could not be read); only the start and the most recent output are searched.".to_string());
                }
            }
            body.push_str(&format!(
                "search: {} matching lines{}\n",
                lines.len(),
                match next {
                    Some(k) => format!(", more may follow: search again with \"line\": {k}"),
                    None => format!(", up to line {}", scanned_to.max(total)),
                }
            ));
        } else {
            let to = from.saturating_add(count.saturating_sub(1)).min(total);
            if from <= to {
                let removed = p.log.as_ref().map_or(0, |l| l.removed_upto);
                let mut start = from;
                if removed >= from {
                    gap = Some(format!(
                        "Lines 1 to {} were removed from the log to save space.",
                        thousands(removed)
                    ));
                    start = removed + 1;
                }
                let mut visit = |e: Entry, _: u64| -> bool {
                    if e.n > to {
                        return false;
                    }
                    let s = e.shown();
                    let k = s.chars().count() + 1;
                    if used + k > budget && !lines.is_empty() {
                        return false;
                    }
                    used += k;
                    last = e.n;
                    lines.push(s);
                    true
                };
                let mem = p.out.range(start, to);
                let in_memory = mem.first().is_some_and(|e| e.n == start);
                if in_memory {
                    for e in mem {
                        if !visit(e, 0) {
                            break;
                        }
                    }
                } else if !p
                    .log
                    .as_ref()
                    .is_some_and(|l| l.problem.is_none() && l.scan(start, &mut visit))
                {
                    gap = Some("These lines are not kept: the log could not be read, and only the start and the most recent output stay in memory.".to_string());
                    for e in p.out.range(start, to) {
                        if !visit(e, 0) {
                            break;
                        }
                    }
                }
            }
            if moves {
                p.cursor = p.cursor.max(last);
            }
            let more = total.saturating_sub(last);
            body.push_str(&format!(
                "lines: {} to {} of {}{}\n",
                if lines.is_empty() {
                    last + 1
                } else {
                    from.max(1)
                },
                last,
                thousands(total),
                if matches!(form, ReadForm::New) && more > 0 {
                    format!(
                        "; {} more new lines: call proc.read again, or use tail",
                        thousands(more)
                    )
                } else {
                    String::new()
                }
            ));
        }
        p.news_lines = p.news_lines.max(p.cursor);
        if !p.running() {
            p.news_end = true;
        }
        if let Some(g) = gap {
            body.push_str(&g);
            body.push('\n');
        }
        body.push('\n');
        let any = !lines.is_empty();
        for l in lines {
            body.push_str(&l);
            body.push('\n');
        }
        Ok((cut_body(body), any))
    }

    // ---- terminals and typed input ------------------------------------------

    /// The terminals of `proc.shell`.
    pub(crate) fn terminals(&self) -> &crate::terminal::Terminals {
        &self.inner.terminals
    }

    /// A new place for the state a terminal's line leaves.
    pub(crate) fn state_file(&self) -> Result<PathBuf, String> {
        fs::create_dir_all(&self.inner.dir)
            .map_err(|e| format!("Galamay's process folder could not be created ({e})"))?;
        let k = {
            let mut st = self.lock();
            st.states += 1;
            st.states
        };
        Ok(self.inner.dir.join(format!(
            "{}-{k}.{}",
            self.inner.run_tag,
            crate::terminal::STATE_EXT
        )))
    }

    /// The `proc.write` call `r` with what the node needs to know of the
    /// process it types into, and that process's number; or why nothing can
    /// be typed.
    pub(crate) fn input_request(
        &self,
        id: &str,
        chat: &str,
        mut r: galamay_node::Request,
    ) -> Result<(galamay_node::Request, u64), String> {
        let mut st = self.lock();
        let p = Self::find(&mut st, id, chat)?;
        if !p.running() {
            return Err(format!("{id} has ended, so nothing can be typed into it."));
        }
        if p.stdin.is_none() {
            return Err(if p.input {
                format!("The input of {id} is closed.")
            } else {
                format!(
                    "{id} was started without an open input. Start its program with proc.run, background true and input true."
                )
            });
        }
        r.context = Some(galamay_node::CallContext::Input {
            instance: p.n,
            program: p.program.clone(),
            args: p.args.clone(),
            cwd: p.cwd.clone(),
            pending: p.unended.clone(),
        });
        Ok((r, p.n))
    }

    /// Types an approved text into the process that was started as number
    /// `n`, then waits for what it answers.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn type_text(
        &self,
        n: u64,
        text: &str,
        enter: bool,
        end: bool,
        wait_secs: Option<u64>,
        until: Option<&str>,
        stop: &AtomicBool,
    ) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let from = {
            let mut st = self.lock();
            let Some(p) = st.procs.get_mut(&n).filter(|p| p.running()) else {
                return Err("The process ended before the text was typed.".into());
            };
            let Some(to) = p.stdin.as_ref() else {
                return Err(format!("The input of {} is closed.", p.id));
            };
            let mut bytes = text.as_bytes().to_vec();
            if enter {
                bytes.push(b'\n');
            }
            let typed = Typed {
                bytes,
                end,
                taken: tx,
            };
            if to.send(typed).is_err() {
                p.stdin = None;
                return Err(format!("The input of {} is closed.", p.id));
            }
            p.unended.push_str(text);
            if enter {
                p.unended.push('\n');
            }
            p.unended = unended(&p.unended).to_string();
            if end {
                p.stdin = None;
            }
            p.out.lines
        };
        match rx.recv_timeout(TAKE_WAIT) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if let Some(p) = self.lock().procs.get_mut(&n) {
                    p.stdin = None;
                }
                return Err(format!("The program closed its input ({e})."));
            }
            Err(_) => {
                return Err(format!(
                    "The program has not read the text in {} seconds. It stays in its input; do not type it again.",
                    TAKE_WAIT.as_secs()
                ));
            }
        }
        let max = self.settings().max_wait_secs;
        let until_at =
            Instant::now() + Duration::from_secs(wait_secs.unwrap_or(TYPED_WAIT).min(max));
        let mut st = self.lock();
        while let Some(p) = st.procs.get(&n) {
            let now = Instant::now();
            if !p.running() || stop.load(Ordering::SeqCst) || now >= until_at {
                break;
            }
            let answered = match until {
                Some(t) => p
                    .out
                    .range(from + 1, u64::MAX)
                    .iter()
                    .any(|e| e.text.contains(t)),
                None => {
                    p.out.lines > from
                        && p.out
                            .last_at
                            .is_some_and(|t| now.saturating_duration_since(t) >= TYPED_QUIET)
                }
            };
            if answered {
                break;
            }
            st = self.nap(st, Duration::from_millis(100));
        }
        Ok(())
    }

    /// The process news for a chat (the lines inside `[processes]`): each
    /// process whose state changed
    /// or that has new output since the AI last heard of it. Marks them
    /// heard.
    pub(crate) fn news(&self, chat: &str) -> Option<String> {
        let mut st = self.lock();
        let now = Instant::now();
        let mut out = String::new();
        let mut count = 0;
        for p in st.procs.values_mut().filter(|p| p.chat == chat) {
            let ended_news = !p.running() && !p.news_end;
            let new_lines = p.out.lines.saturating_sub(p.news_lines.max(p.cursor));
            if !ended_news && new_lines == 0 {
                continue;
            }
            count += 1;
            if count > 8 {
                continue;
            }
            let when = match p.ended {
                Some(t) => format!(
                    ", {} ago, after {}",
                    secs_text(now.saturating_duration_since(t)),
                    secs_text(p.ran(now))
                ),
                None => format!(", for {}", secs_text(p.ran(now))),
            };
            out.push_str(&format!(
                "{} {}: {}{when}; {} new lines since your last read (proc.read {})\n",
                p.id,
                p.short_command(120),
                p.state(),
                thousands(new_lines),
                p.id
            ));
            p.news_end = !p.running();
            p.news_lines = p.out.lines;
        }
        if count > 8 {
            out.push_str(&format!("and {} more: proc.list shows them\n", count - 8));
        }
        (!out.is_empty()).then_some(out)
    }

    // ---- the core's and the app's calls -------------------------------------

    /// The background processes that ended by themselves, stopped by neither
    /// the user nor the AI, and whose end is in no result yet.
    pub(crate) fn ended_by_themselves(&self) -> Vec<EndedProc> {
        let st = self.lock();
        let mut out: Vec<EndedProc> = st
            .procs
            .values()
            .filter(|p| p.background && !p.news_end && !p.end_shown && p.could_not_start.is_none())
            .filter_map(|p| {
                match p.stop_by {
                    None | Some(StopBy::Limit | StopBy::TooMuch) => {}
                    Some(_) => return None,
                }
                Some(EndedProc {
                    n: p.n,
                    id: p.id.clone(),
                    chat: p.chat.clone(),
                    how: match p.exit_code {
                        Some(c) => format!("ended with exit code {c}"),
                        None => "ended without an exit code".into(),
                    },
                    at: p.ended?,
                })
            })
            .collect();
        out.sort_by_key(|e| e.n);
        out
    }

    /// Whether the end of the run `n` is still in no result.
    pub(crate) fn end_untold(&self, n: u64) -> bool {
        self.lock()
            .procs
            .get(&n)
            .is_some_and(|p| !p.news_end && !p.end_shown)
    }

    /// The AI has been told how the run `n` ended: the next results leave it
    /// out.
    pub(crate) fn end_told(&self, n: u64) {
        if let Some(p) = self.lock().procs.get_mut(&n) {
            p.news_end = true;
        }
    }

    /// A user message: a command of the task running in the foreground goes
    /// on in the background, so the step ends.
    pub(crate) fn to_background_task(&self, task: &str) {
        let mut st = self.lock();
        for p in st.procs.values_mut() {
            if p.task == task && p.running() && !p.background {
                p.to_background = true;
            }
        }
        drop(st);
        self.inner.cv.notify_all();
    }

    /// Stops the run `n` as the user's Stop of its task does.
    pub(crate) fn stop_run(&self, n: u64) {
        let mut st = self.lock();
        if let Some(p) = st.procs.get_mut(&n).filter(|p| p.running()) {
            p.stop_by.get_or_insert(StopBy::User);
            if let Some(c) = &p.control {
                let _ = c.send(Control::Kill);
            }
        }
    }

    /// Stops every process a task started (the user's Stop, or undo).
    pub(crate) fn stop_task(&self, task: &str) {
        let mut st = self.lock();
        for p in st.procs.values_mut() {
            if p.task == task && p.running() {
                p.stop_by.get_or_insert(StopBy::User);
                if let Some(c) = &p.control {
                    let _ = c.send(Control::Kill);
                }
            }
        }
    }

    /// The side panel's Stop for one process: only a running process of
    /// `chat`, the chat its tab shows. Ids start again with each run of
    /// Galamay, so an id alone could name another process.
    pub(crate) fn stop_in_chat(&self, id: &str, chat: &str) -> Result<(), String> {
        let mine = self
            .lock()
            .procs
            .values()
            .any(|p| p.id == id && p.chat == chat && p.running());
        if !mine {
            return Err(format!("No running process {id} in this chat."));
        }
        self.stop(id)
    }

    /// The desktop app's Stop for one process.
    pub(crate) fn stop(&self, id: &str) -> Result<(), String> {
        let mut st = self.lock();
        let p = st
            .procs
            .values_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("No process {id}."))?;
        if p.running() {
            p.stop_by.get_or_insert(StopBy::User);
            if let Some(c) = &p.control {
                let _ = c.send(Control::Kill);
            }
        }
        Ok(())
    }

    /// More time for a command in the foreground.
    pub(crate) fn more_time(&self, id: &str, secs: u64) -> Result<(), String> {
        let mut st = self.lock();
        let p = st
            .procs
            .values_mut()
            .find(|p| p.id == id && p.running())
            .ok_or_else(|| format!("No running process {id}."))?;
        let d = p
            .deadline
            .as_mut()
            .ok_or_else(|| format!("{id} runs in the background; it has no wait."))?;
        *d += Duration::from_secs(secs.min(galamay_node::WAIT_MAX));
        self.send_card_end(p);
        Ok(())
    }

    /// Moves a command in the foreground to the background now.
    pub(crate) fn to_background(&self, id: &str) -> Result<(), String> {
        let mut st = self.lock();
        let p = st
            .procs
            .values_mut()
            .find(|p| p.id == id && p.running())
            .ok_or_else(|| format!("No running process {id}."))?;
        p.to_background = true;
        drop(st);
        self.inner.cv.notify_all();
        Ok(())
    }

    /// Sets or clears the time limit of a running process.
    pub(crate) fn set_limit(&self, id: &str, secs: Option<u64>) -> Result<(), String> {
        let mut st = self.lock();
        let p = st
            .procs
            .values_mut()
            .find(|p| p.id == id && p.running())
            .ok_or_else(|| format!("No running process {id}."))?;
        p.limit = secs.map(|s| p.started + Duration::from_secs(s));
        p.limit_secs = secs;
        let n = p.n;
        drop(st);
        self.notify_changed(n);
        Ok(())
    }

    /// Lines of a process's output for the app.
    pub(crate) fn output(&self, id: &str, from: u64, max: u64) -> Result<OutputPage, String> {
        let st = self.lock();
        let p = st
            .procs
            .values()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("No process {id}."))?;
        let total = p.out.lines;
        let from = from.max(1);
        let to = from.saturating_add(max.clamp(1, 2_000) - 1).min(total);
        let mut lines = Vec::new();
        let mut gap = None;
        let mem = p.out.range(from, to);
        if mem.first().is_some_and(|e| e.n == from) || from > to {
            lines = mem.iter().map(Entry::shown).collect();
        } else if let Some(l) = p.log.as_ref().filter(|l| l.problem.is_none()) {
            if l.removed_upto >= from {
                gap = Some(format!(
                    "Lines 1 to {} were removed from the log to save space.",
                    l.removed_upto
                ));
            }
            l.scan(from.max(l.removed_upto + 1), |e, _| {
                if e.n > to {
                    return false;
                }
                lines.push(e.shown());
                true
            });
        } else {
            gap = Some("Older lines are not kept.".into());
            lines = mem.iter().map(Entry::shown).collect();
        }
        let first = lines
            .first()
            .and_then(|l| l.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(from);
        Ok(OutputPage {
            from: first,
            to: first + lines.len() as u64 - u64::from(!lines.is_empty()),
            lines,
            total,
            gap,
        })
    }

    fn info_of(&self, p: &Proc, now: Instant) -> ProcessInfo {
        ProcessInfo {
            id: p.id.clone(),
            chat: p.chat.clone(),
            chat_label: p.label.clone(),
            tab: Some(p.tab),
            task: p.task.clone(),
            step: p.step,
            card_id: p.card_id.clone(),
            program: galamay_node::shown_path(&p.program),
            args: p.args.clone(),
            line: p.typed.clone().unwrap_or_else(|| p.line.clone()),
            cwd: galamay_node::shown_path(&p.cwd),
            background: p.background,
            running: p.running(),
            state: state_for_user(&p.state()),
            ended: p.how_ended(),
            exit_code: p.exit_code,
            started_at: wall_ms(p.started_wall),
            running_ms: ms(p.ran(now)),
            last_output_ms_ago: p.out.last_at.map(|t| ms(now.saturating_duration_since(t))),
            limit_left_ms: p
                .limit
                .filter(|_| p.running())
                .map(|l| ms(l.saturating_duration_since(now))),
            stopped_by: p.stop_by.map(|s| s.who().to_string()),
            output_lines: p.out.lines,
            output_bytes: p.out.bytes,
            log: p.log.as_ref().map(|l| {
                galamay_node::without_verbatim(&l.path())
                    .display()
                    .to_string()
            }),
            log_problem: p.log.as_ref().and_then(|l| l.problem.clone()),
            pid: p.pid,
            detached: p.detached,
            earlier: false,
            ports: Vec::new(),
            restarts: p.restarts,
            can_restart: p.can_restart(),
            takes_input: p.running() && p.stdin.is_some(),
        }
    }

    /// Every process known, running ones first, then those of earlier runs.
    pub(crate) fn list(&self) -> Vec<ProcessInfo> {
        let st = self.lock();
        let now = Instant::now();
        let mut v: Vec<ProcessInfo> = st.procs.values().map(|p| self.info_of(p, now)).collect();
        v.sort_by_key(|i| !i.running);
        drop(st);
        let owned = self.owned_ports();
        for i in &mut v {
            if i.running {
                i.ports = owned
                    .iter()
                    .filter(|o| o.owner.as_ref().is_some_and(|(id, _)| *id == i.id))
                    .map(|o| ListenPort {
                        port: o.port,
                        address: o.address.clone(),
                        pid: o.pid,
                        name: o.name.clone(),
                    })
                    .collect();
            }
        }
        let st = self.lock();
        for o in &st.earlier {
            v.push(ProcessInfo {
                id: String::new(),
                chat: String::new(),
                chat_label: galamay_protocol::wire::ChatLabel::default(),
                tab: None,
                task: o.task.clone(),
                step: o.step,
                card_id: String::new(),
                program: String::new(),
                args: Vec::new(),
                line: o.line.clone(),
                cwd: o.cwd.clone(),
                background: true,
                running: false,
                state: state_for_user(&o.state),
                // One that may still run has not ended as far as Galamay knows.
                ended: (!o.may_run).then_some(ProcessEnd::Stopped),
                exit_code: None,
                started_at: o.started_at.saturating_mul(1000),
                running_ms: 0,
                last_output_ms_ago: None,
                limit_left_ms: None,
                stopped_by: None,
                output_lines: 0,
                output_bytes: 0,
                log: o.log.clone(),
                log_problem: None,
                pid: o.pid,
                detached: o.may_run,
                earlier: true,
                ports: Vec::new(),
                restarts: 0,
                can_restart: false,
                takes_input: false,
            });
        }
        v
    }

    /// The `processes` message list for a chat.
    pub(crate) fn entries(&self, chat: &str) -> Vec<ProcessEntry> {
        let st = self.lock();
        let now = Instant::now();
        let mut mine: Vec<&Proc> = st.procs.values().filter(|p| p.chat == chat).collect();
        mine.sort_by_key(|p| (!p.running(), std::cmp::Reverse(p.n)));
        mine.into_iter()
            .take(MAX_PROCESS_ENTRIES)
            .map(|p| ProcessEntry {
                id: p.id.clone(),
                command: p.short_command(galamay_protocol::wire::MAX_PROCESS_COMMAND_CHARS),
                running: p.running(),
                state: {
                    let s = state_for_user(&p.state());
                    if s.chars().count() > galamay_protocol::wire::MAX_PROCESS_STATE_CHARS {
                        s.chars()
                            .take(galamay_protocol::wire::MAX_PROCESS_STATE_CHARS - 1)
                            .chain(std::iter::once('…'))
                            .collect()
                    } else {
                        s
                    }
                },
                started_at: wall_ms(p.started_wall),
                running_ms: ms(p.ran(now)),
                ended: p.how_ended(),
            })
            .collect()
    }

    /// Whether a chat has processes this run.
    pub(crate) fn has_processes(&self, chat: &str) -> bool {
        self.lock().procs.values().any(|p| p.chat == chat)
    }

    // ---- logs ---------------------------------------------------------------

    /// `None` when `path` is no file a terminal line saves its state to.
    /// Else whether the line is of this run of Galamay: then it may still
    /// run and write it. The one rule both ways of deleting logs keep to.
    fn state_of_this_run(&self, path: &Path) -> Option<bool> {
        path.extension()
            .filter(|x| *x == crate::terminal::STATE_EXT)?;
        Some(
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&self.inner.run_tag)),
        )
    }

    /// Deletes logs as the retention setting and the caps say. Logs of
    /// running processes are kept.
    pub(crate) fn sweep_logs(&self) {
        let (retention, keep) = {
            let st = self.lock();
            let keep: Vec<PathBuf> = st
                .procs
                .values()
                .filter(|p| p.running())
                .flat_map(|p| {
                    let mut v = p.log.as_ref().map(Log::files).unwrap_or_default();
                    if p.detached {
                        v.push(
                            self.inner
                                .dir
                                .join(format!("{}-p{}.out", self.inner.run_tag, p.n)),
                        );
                    }
                    v
                })
                .collect();
            (st.settings.log_retention, keep)
        };
        let Ok(rd) = fs::read_dir(&self.inner.dir) else {
            return;
        };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = rd
            .filter_map(Result::ok)
            .filter(|e| {
                // The state of a terminal is no log: it is deleted when its
                // line ends, and here when Galamay ended before the line.
                let path = e.path();
                let Some(this_run) = self.state_of_this_run(&path) else {
                    return true;
                };
                if !this_run {
                    let _ = fs::remove_file(&path);
                }
                false
            })
            .filter_map(|e| {
                let file = e.metadata().ok().filter(fs::Metadata::is_file);
                file.map(|m| {
                    (
                        m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        m.len(),
                        e.path(),
                    )
                })
            })
            .filter(|(_, _, p)| !keep.contains(p))
            .collect();
        files.sort();
        let week = Duration::from_secs(7 * 24 * 3600);
        let now = SystemTime::now();
        let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for f in files {
            let old = now.duration_since(f.0).is_ok_and(|age| age > week);
            if retention == LogRetention::SevenDays && old {
                let _ = fs::remove_file(&f.2);
            } else {
                kept.push(f);
            }
        }
        let mut total: u64 = kept.iter().map(|f| f.1).sum();
        let mut count = kept.len() + keep.len();
        for f in kept {
            if total <= LOGS_MAX_BYTES && count <= LOGS_MAX_FILES {
                break;
            }
            if remove_log(&f.2).is_ok() {
                total = total.saturating_sub(f.1);
                count -= 1;
            }
        }
    }

    /// "Clear now": deletes every log of a process that is not running.
    /// Returns how many files were deleted.
    pub(crate) fn clear_logs(&self) -> usize {
        // Held to the end: a process that starts meanwhile would have a new
        // log that is not among those to keep.
        let mut st = self.lock();
        let keep: Vec<PathBuf> = st
            .procs
            .values()
            .filter(|p| p.running())
            .flat_map(|p| {
                let mut v = p.log.as_ref().map(Log::files).unwrap_or_default();
                v.push(
                    self.inner
                        .dir
                        .join(format!("{}-p{}.out", self.inner.run_tag, p.n)),
                );
                v
            })
            .collect();
        let Ok(rd) = fs::read_dir(&self.inner.dir) else {
            return 0;
        };
        let mut n = 0;
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            if self.state_of_this_run(&p) != Some(true)
                && !keep.contains(&p)
                && p.is_file()
                && remove_log(&p).is_ok()
            {
                n += 1;
            }
        }
        for p in st.procs.values_mut().filter(|p| !p.running()) {
            if let Some(l) = p.log.as_mut() {
                l.problem = Some("Log cleared.".into());
                l.cleared = true;
            }
        }
        n
    }

    // ---- quitting -----------------------------------------------------------

    /// Galamay quits: processes are stopped, or background processes left
    /// running as the setting says, and the journal records which.
    pub(crate) fn shutdown(&self) {
        let mut left = Vec::new();
        {
            let mut st = self.lock();
            st.closed = true;
            let now = Instant::now();
            for p in st.procs.values_mut().filter(|p| p.running()) {
                if p.detached {
                    left.push((
                        p.task.clone(),
                        p.step,
                        RunEnd {
                            state: "left running when Galamay quit; Galamay can no longer stop it"
                                .into(),
                            exit_code: None,
                            ran_ms: ms(p.ran(now)),
                            stopped_by: None,
                            left_running: true,
                        },
                    ));
                    if let Some(l) = p.log.as_mut() {
                        l.footer("left running when Galamay quit");
                    }
                    p.control = None;
                } else {
                    p.stop_by.get_or_insert(StopBy::Galamay);
                    if let Some(c) = &p.control {
                        let _ = c.send(Control::Kill);
                    }
                }
            }
        }
        for (task, step, end) in left {
            let _ = self.inner.node.run_ended(&task, step, end);
        }
        let until = Instant::now() + Duration::from_secs(5);
        let mut st = self.lock();
        while st.procs.values().any(|p| p.running() && !p.detached) && Instant::now() < until {
            st = self.nap(st, Duration::from_millis(100));
        }
    }
}

/// A mutex, also one a panic left locked: what it holds stays usable.
fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn no_longer_known() -> String {
    "The process is no longer known.".to_string()
}

fn remove_log(path: &Path) -> std::io::Result<()> {
    galamay_node::fault::at("procs.remove_log", path).and_then(|()| fs::remove_file(path))
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// A body within what one result may hold.
fn cut_body(body: String) -> String {
    // The size of a result for the chat's site (section 5), as set for the
    // thread that runs the call.
    let max = galamay_node::result_body_limit();
    if body.chars().count() <= max {
        return body;
    }
    let mut s: String = body.chars().take(max - 80).collect();
    s.push_str("\n… cut to fit one result; proc.read reads the rest.");
    s
}

fn load_settings(dir: &Path) -> (ProcessSettings, Option<String>) {
    let path = dir.join(PROCESS_SETTINGS_FILE);
    match fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (ProcessSettings::default(), None),
        Err(e) => (
            ProcessSettings::default(),
            Some(format!(
                "The process settings could not be read ({e}); the defaults apply."
            )),
        ),
        Ok(text) => match serde_json::from_str::<ProcessSettings>(&text) {
            Ok(s) if (60..=galamay_node::WAIT_MAX).contains(&s.max_wait_secs) => (s, None),
            _ => (
                ProcessSettings::default(),
                Some("The process settings file is not valid; the defaults apply.".into()),
            ),
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_without_enter_stays_the_start_of_the_line() {
        for (typed, open) in [
            ("", ""),
            ("r", "r"),
            ("r\n", ""),
            ("a\nb", "b"),
            ("a\nrm \\\n-rf", "rm \\\n-rf"),
            ("a `\r\nb\nc", "c"),
        ] {
            assert_eq!(unended(typed), open, "{typed:?}");
        }
    }

    fn texts(v: Vec<(String, bool)>) -> Vec<(String, bool)> {
        v
    }

    #[test]
    fn output_is_cleaned_into_lines() {
        let mut d = Decoder::default();
        assert_eq!(
            texts(d.feed(b"\x1b[32mgreen\x1b[0m\r\n10%\r50%\r100%\ndone")),
            vec![("green".to_string(), false), ("100%".to_string(), false)]
        );
        assert!(d.has_partial());
        assert_eq!(d.flush(true), vec![("done".to_string(), false)]);
        // A character split across chunks, and an invalid byte.
        let mut d = Decoder::default();
        assert!(d.feed(&[0xc3]).is_empty());
        assert_eq!(d.feed(&[0xa9, b'\n']), vec![("é".to_string(), false)]);
        assert_eq!(d.feed(b"a\xffb\n"), vec![("a\u{FFFD}b".to_string(), false)]);
        // Control characters are escaped, tabs kept, OSC titles removed.
        assert_eq!(
            d.feed(b"\x1b]0;title\x07x\ty\x01\n"),
            vec![("x\ty\\u{1}".to_string(), false)]
        );
        // A long line is split.
        let mut d = Decoder::default();
        let long = vec![b'x'; LINE_SPLIT + 5];
        let out = d.feed(&long);
        assert_eq!(out.len(), 1);
        assert!(out[0].1);
    }

    #[test]
    fn log_lines_read_back() {
        let e = Entry {
            n: 7,
            err: true,
            tenths: 123,
            text: "a| b".into(),
            cont: true,
        };
        let line = e.log_line();
        assert_eq!(line, "e+ 12.3| a| b\n");
        assert_eq!(Entry::parse(7, &line), Some(e.clone()));
        assert_eq!(e.shown(), "7 e+ 12.3| a| b");
    }

    #[test]
    fn logs_rotate_and_read_by_line() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::create(dir.path().join("t-p1"), vec!["galamay process p1".into()]);
        for n in 1..=1000 {
            log.write(&Entry {
                n,
                err: false,
                tenths: n,
                text: format!("line {n}"),
                cont: false,
            });
        }
        let mut got = Vec::new();
        assert!(log.scan(600, |e, _| {
            got.push(e.n);
            got.len() < 3
        }));
        assert_eq!(got, vec![600, 601, 602]);
        assert!(log.problem.is_none());
    }

    fn line(n: u64) -> Entry {
        Entry {
            n,
            err: false,
            tenths: n,
            text: format!("line {n}"),
            cont: false,
        }
    }

    fn read(log: &Log, from: u64) -> Vec<u64> {
        let mut got = Vec::new();
        assert!(log.scan(from, |e, _| {
            assert_eq!(e.text, format!("line {}", e.n));
            got.push(e.n);
            true
        }));
        got
    }

    #[test]
    fn old_parts_of_a_long_log_go_and_the_rest_reads_on_across_the_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::create(dir.path().join("t-p1"), vec!["galamay process p1".into()]);
        // Six parts of ten lines each: a part is full once it holds its share.
        for n in 1..=60 {
            if n > 1 && n % 10 == 1 {
                log.seg_bytes = SEGMENT_BYTES;
            }
            log.write(&line(n));
        }
        assert!(log.problem.is_none());
        let files = log.files();
        assert_eq!(files.len(), SEGMENTS_KEPT, "{files:?}");
        assert_eq!(log.removed_upto, 20);
        assert!(!dir.path().join("t-p1.log").exists());
        assert!(!dir.path().join("t-p1.1.log").exists());
        assert!(files.iter().all(|f| f.exists()), "{files:?}");
        assert_eq!(log.path(), dir.path().join("t-p1.5.log"));
        assert_eq!(read(&log, 21), (21..=60).collect::<Vec<_>>());
        assert_eq!(read(&log, 39), (39..=60).collect::<Vec<_>>());
        // What was removed is not read as if it were something else.
        assert!(!log.scan(5, |_, _| true));
        // Each part says which part it is.
        let last = fs::read_to_string(log.path()).unwrap();
        assert!(
            last.starts_with("# galamay process p1\n# continued, part 6\n"),
            "{last}"
        );

        // A part that is gone from the disk is said to be unreadable.
        fs::remove_file(dir.path().join("t-p1.3.log")).unwrap();
        assert!(!log.scan(31, |_, _| true));
    }

    #[test]
    fn a_log_goes_on_in_the_same_file_after_its_end_was_written() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Log::create(dir.path().join("t-p1"), Vec::new());
        log.write(&line(1));
        log.footer("exited with code 0");
        // Nothing is written to an ended log.
        log.write(&line(2));
        log.resume(2);
        log.resume(2);
        log.write(&line(2));
        assert_eq!(read(&log, 1), [1, 2]);
        let text = fs::read_to_string(log.path()).unwrap();
        assert!(
            text.contains("| line 1\n# ended: exited with code 0\no 0.2| line 2\n"),
            "{text}"
        );
        // A line that is damaged is passed over and the numbers hold.
        fs::write(
            log.path(),
            "o 0.1| line 1\n\u{0}\u{0}damaged\no 0.3| line 3\n",
        )
        .unwrap();
        log.index = vec![(1, 0, 0)];
        assert_eq!(read(&log, 1), [1, 3]);
    }

    #[test]
    fn a_log_that_cannot_be_written_says_why_and_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        // The folder is not there.
        let mut log = Log::create(dir.path().join("no/t-p1"), Vec::new());
        let why = log.problem.clone().unwrap();
        assert!(why.starts_with("Log stopped: "), "{why}");
        log.write(&line(1));
        log.footer("x");
        log.resume(2);
        assert!(!log.scan(1, |_, _| true));
        assert!(log.files().is_empty());

        // A write that fails: a file open for reading only.
        let mut log = Log::create(dir.path().join("t-p2"), Vec::new());
        log.file = Some(File::open(log.path()).unwrap());
        log.write(&line(1));
        assert!(log.problem.as_deref().unwrap().starts_with("Log stopped: "));
        assert!(log.file.is_none());

        // The next part cannot be made: the lines so far stay.
        let mut log = Log::create(dir.path().join("t-p3"), Vec::new());
        log.write(&line(1));
        fs::create_dir(dir.path().join("t-p3.1.log")).unwrap();
        log.seg_bytes = SEGMENT_BYTES;
        log.write(&line(2));
        assert!(log.problem.is_some());
        assert_eq!(
            fs::read_to_string(dir.path().join("t-p3.log")).unwrap(),
            "o 0.1| line 1\n"
        );

        // The file of an ended log was removed: it is not made anew half empty.
        let mut log = Log::create(dir.path().join("t-p4"), Vec::new());
        log.footer("done");
        fs::remove_file(log.path()).unwrap();
        log.resume(2);
        assert!(log.problem.is_some());

        log.fail(&std::io::Error::from(std::io::ErrorKind::StorageFull));
        assert_eq!(
            log.problem.as_deref(),
            Some("Log stopped: the disk is full.")
        );
    }

    #[test]
    fn a_settings_file_that_is_damaged_or_out_of_range_is_named_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            load_settings(dir.path()),
            (ProcessSettings::default(), None)
        );
        let file = dir.path().join(PROCESS_SETTINGS_FILE);
        for bad in [
            "{",
            "7",
            "{\"max_wait_secs\": 59}",
            "{\"max_wait_secs\": 99999}",
        ] {
            fs::write(&file, bad).unwrap();
            let (s, warning) = load_settings(dir.path());
            assert_eq!(s, ProcessSettings::default(), "{bad}");
            assert!(warning.unwrap().contains("not valid"), "{bad}");
            assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        }
        fs::write(&file, "{\"on_quit\": \"leave_running\", \"unknown\": 1}").unwrap();
        let (s, warning) = load_settings(dir.path());
        assert_eq!((s.on_quit, warning), (OnQuit::LeaveRunning, None));
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let (s, warning) = load_settings(dir.path());
        assert_eq!(s, ProcessSettings::default());
        assert!(warning.unwrap().contains("could not be read"));
    }

    #[test]
    fn times_and_numbers_are_said_in_words() {
        for (secs, said) in [
            (0, "0 s"),
            (59, "59 s"),
            (61, "61 s (1 min 1 s)"),
            (3_725, "3725 s (1 h 2 min)"),
        ] {
            assert_eq!(secs_text(Duration::from_secs(secs)), said);
        }
        let short = "x".repeat(10);
        assert_eq!(cut_body(short.clone()), short);
        let long = "y".repeat(galamay_node::result_body_limit() + 1);
        let cut = cut_body(long);
        assert!(cut.chars().count() <= galamay_node::result_body_limit());
        assert!(cut.ends_with("proc.read reads the rest."));
    }
}

#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod shown_tests;

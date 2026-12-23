//! The extra tools the engine runs (section 6, "Extra tools"): system
//! information, the clipboard and screenshots. The SQLite tools run in the
//! node.
//!
//! Each reaches the computer's system through a small trait, so tests use a
//! fake and never touch the real clipboard, screen or machine. The real
//! implementations are made only by [`ExtraBackends::system`], which the
//! desktop app and `galamayd` call; [`EngineConfig::new`] starts with
//! backends that say the feature is not available.
//!
//! What the user is asked to approve is fixed before the approval is
//! offered: a clipboard read reads the clipboard and a screen capture takes
//! its picture then, the user sees exactly that text or picture, and an
//! allowed call hands over exactly what was shown. The held content is kept
//! in memory only, by call, and dropped when the call runs or its task ends.

use std::collections::VecDeque;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use galamay_node::{ScreenTarget, parse_screen_target, shown_text};
use galamay_protocol::extras::{CLIPBOARD_MAX_CHARS, CLIPBOARD_READ_CHARS, ExtraTools};
use galamay_protocol::wire::{
    ExtraKind, ExtraPreview, ImagePreview, MAX_EXTRA_TEXT_CHARS, MAX_IMAGE_WHAT_CHARS,
};
use serde_json::{Map, Value};

use crate::attach::{NewFile, size_words};

// Built everywhere so its tests run everywhere; Windows has its own capture.
#[cfg_attr(windows, allow(dead_code))]
mod grab;
mod picture;
mod real;
mod report;

pub use report::{DiskFact, SystemFacts};

/// The settings file in the data folder.
pub const EXTRA_TOOLS_FILE: &str = "extra-tools.json";

/// Reads the "Extra tools" settings, or the defaults (all off).
pub(crate) fn load(dir: &std::path::Path) -> ExtraTools {
    std::fs::read(dir.join(EXTRA_TOOLS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Writes the settings: a temporary file, then a rename.
pub(crate) fn save(dir: &std::path::Path, settings: &ExtraTools) -> Result<(), String> {
    let tmp = dir.join(format!("{EXTRA_TOOLS_FILE}.tmp"));
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, dir.join(EXTRA_TOOLS_FILE)))
        .map_err(|e| format!("the extra tool settings could not be saved ({e})"))
}

/// The text of the clipboard, in and out.
pub trait Clipboard: Send + Sync {
    /// The text on the clipboard, or `None` when it holds no text.
    fn read_text(&self) -> Result<Option<String>, String>;
    /// Replaces the clipboard with `text`.
    fn write_text(&self, text: &str) -> Result<(), String>;
}

/// A picture of pixels, as the screen gives it.
#[derive(Debug, Clone)]
pub struct RawImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height` pixels, four bytes each: red, green, blue, alpha.
    pub rgba: Vec<u8>,
}

/// A window the user can choose.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowChoice {
    /// The system's number for it, valid while it exists.
    pub id: u32,
    /// Its title, escaped and cut for display.
    pub title: String,
    /// The program it belongs to, escaped and cut for display.
    pub app: String,
}

/// The screens and windows.
pub trait ScreenSource: Send + Sync {
    /// How many screens there are.
    fn screen_count(&self) -> Result<u32, String>;
    /// A picture of screen `n`, counted from 1.
    fn capture_screen(&self, n: u32) -> Result<RawImage, String>;
    /// The windows that can be captured.
    fn windows(&self) -> Result<Vec<WindowChoice>, String>;
    /// A picture of one window.
    fn capture_window(&self, id: u32) -> Result<RawImage, String>;
    /// Why a single window cannot be captured here, when that is so: only
    /// the whole screen can. Said to the AI as it is.
    fn windows_unsupported(&self) -> Option<String> {
        None
    }
}

/// The machine, for `sys.info`. Nothing that names its user or its place on
/// a network is part of what it gives.
pub trait SystemSource: Send + Sync {
    /// The operating system, processor, memory and disks.
    fn facts(&self) -> SystemFacts;
    /// The first line of `<tool> --version`, found by a direct lookup on
    /// PATH (never in `skip`, never through a shell) with a short time limit.
    fn tool_version(&self, tool: &str, skip: &[PathBuf]) -> Option<String>;
}

/// Where the extra tools reach the system.
#[derive(Clone)]
pub struct ExtraBackends {
    /// The clipboard.
    pub clipboard: Arc<dyn Clipboard>,
    /// The screens and windows.
    pub screen: Arc<dyn ScreenSource>,
    /// The machine.
    pub system: Arc<dyn SystemSource>,
}

impl fmt::Debug for ExtraBackends {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtraBackends").finish_non_exhaustive()
    }
}

struct Unavailable;

const NOT_AVAILABLE: &str = "this is not available in this build of Galamay";

impl Clipboard for Unavailable {
    fn read_text(&self) -> Result<Option<String>, String> {
        Err(NOT_AVAILABLE.into())
    }
    fn write_text(&self, _: &str) -> Result<(), String> {
        Err(NOT_AVAILABLE.into())
    }
}

impl ScreenSource for Unavailable {
    fn screen_count(&self) -> Result<u32, String> {
        Err(NOT_AVAILABLE.into())
    }
    fn capture_screen(&self, _: u32) -> Result<RawImage, String> {
        Err(NOT_AVAILABLE.into())
    }
    fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        Err(NOT_AVAILABLE.into())
    }
    fn capture_window(&self, _: u32) -> Result<RawImage, String> {
        Err(NOT_AVAILABLE.into())
    }
}

impl SystemSource for Unavailable {
    fn facts(&self) -> SystemFacts {
        SystemFacts::default()
    }
    fn tool_version(&self, _: &str, _: &[PathBuf]) -> Option<String> {
        None
    }
}

impl ExtraBackends {
    /// Backends that reach nothing: every extra tool that needs the system
    /// answers that it is not available. What [`crate::EngineConfig::new`]
    /// starts with, so no test reaches the real clipboard or screen by
    /// accident.
    pub fn unavailable() -> Self {
        Self {
            clipboard: Arc::new(Unavailable),
            screen: Arc::new(Unavailable),
            system: Arc::new(Unavailable),
        }
    }

    /// The real clipboard, screens and machine.
    pub fn system() -> Self {
        real::backends()
    }
}

impl Default for ExtraBackends {
    fn default() -> Self {
        Self::unavailable()
    }
}

/// What is held for a call between its approval being offered and the call
/// running.
#[derive(Clone)]
enum Held {
    /// The clipboard text the user was shown.
    Text(String),
    /// The picture the user was shown.
    Image {
        png: Arc<Vec<u8>>,
        width: u32,
        height: u32,
        what: String,
        original: Option<(u32, u32)>,
    },
}

/// At most this many calls hold something at once.
const HELD_MAX: usize = 8;

/// The backends and what is held for approvals.
#[derive(Clone)]
pub(crate) struct ExtraState {
    backends: ExtraBackends,
    held: Arc<Mutex<VecDeque<(String, Held)>>>,
}

/// What a run of an extra tool gives.
pub(crate) struct RunOutput {
    pub ok: bool,
    pub body: String,
    /// A file to attach to the chat, and how to say it in the body.
    pub file: Option<NewFile>,
}

fn fail(body: impl Into<String>) -> RunOutput {
    RunOutput {
        ok: false,
        body: body.into(),
        file: None,
    }
}

/// Text from the system escaped for display (section 7 item 11).
#[cfg(windows)]
pub(crate) fn escape_for_display(s: &str) -> String {
    shown_text(s, usize::MAX / 2).0
}

/// `s` as a sentence: a capital letter first and a full stop last.
fn sentence(s: &str) -> String {
    let mut chars = s.trim().chars();
    let mut out: String = chars
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .collect();
    out.push_str(chars.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

fn clip_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl ExtraState {
    pub(crate) fn new(backends: ExtraBackends) -> Self {
        Self {
            backends,
            held: Arc::default(),
        }
    }

    fn put(&self, key: &str, item: Held) {
        let mut g = self
            .held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.retain(|(k, _)| k != key);
        g.push_back((key.to_owned(), item));
        while g.len() > HELD_MAX {
            g.pop_front();
        }
    }

    fn take(&self, key: &str) -> Option<Held> {
        let mut g = self
            .held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let i = g.iter().position(|(k, _)| k == key)?;
        g.remove(i).map(|(_, h)| h)
    }

    /// Drops everything held for the cards of `task` (a card id starts with
    /// `<task>:`).
    pub(crate) fn forget_task(&self, task: &str) {
        let prefix = format!("{task}:");
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|(k, _)| !k.starts_with(&prefix));
    }

    /// Drops everything held.
    pub(crate) fn forget_all(&self) {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Fixes what the user will be shown before the approval of a call is
    /// offered, and holds it under `card`. `Ok(None)` for a tool with
    /// nothing to add; `Err` when the call cannot be offered at all.
    pub(crate) fn prepare(
        &self,
        card: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Result<Option<ExtraPreview>, String> {
        match tool {
            "clipboard.read" => {
                let text = self
                    .backends
                    .clipboard
                    .read_text()
                    .map_err(|e| format!("Galamay could not read the clipboard: {e}."))?
                    .unwrap_or_default();
                let chars = text.chars().count() as u64;
                let shown = if text.is_empty() {
                    None
                } else {
                    Some(shown_text(&text, MAX_EXTRA_TEXT_CHARS - 200).0)
                };
                let complete = chars as usize <= MAX_EXTRA_TEXT_CHARS - 200;
                self.put(card, Held::Text(text));
                Ok(Some(ExtraPreview {
                    kind: ExtraKind::ClipboardRead,
                    text: shown,
                    text_chars: Some(chars),
                    text_complete: complete,
                    image: None,
                    choose_window: false,
                }))
            }
            "clipboard.write" => {
                let chars = args
                    .get("text")
                    .and_then(Value::as_str)
                    .map_or(0, |t| t.chars().count() as u64);
                Ok(Some(ExtraPreview {
                    kind: ExtraKind::ClipboardWrite,
                    text: None,
                    text_chars: Some(chars),
                    text_complete: true,
                    image: None,
                    choose_window: false,
                }))
            }
            "screen.capture" => {
                let target = match args.get("target").and_then(Value::as_str) {
                    None => ScreenTarget::Screen(1),
                    Some(t) => parse_screen_target(t)?,
                };
                match target {
                    ScreenTarget::Window => {
                        if let Some(why) = self.backends.screen.windows_unsupported() {
                            return Err(sentence(&why));
                        }
                        Ok(Some(ExtraPreview {
                            kind: ExtraKind::Screen,
                            text: None,
                            text_chars: None,
                            text_complete: true,
                            image: None,
                            choose_window: true,
                        }))
                    }
                    ScreenTarget::Screen(n) => {
                        let count =
                            self.backends.screen.screen_count().map_err(|e| {
                                format!("Galamay could not reach the screens: {e}.")
                            })?;
                        if n > count {
                            return Err(format!(
                                "There is no screen {n}: this computer has {count}."
                            ));
                        }
                        let raw = self
                            .backends
                            .screen
                            .capture_screen(n)
                            .map_err(|e| format!("Galamay could not take the picture: {e}."))?;
                        self.hold_picture(card, &raw, format!("Screen {n}"))
                            .map(Some)
                    }
                }
            }
            _ => Ok(None),
        }
    }

    fn hold_picture(
        &self,
        card: &str,
        raw: &RawImage,
        what: String,
    ) -> Result<ExtraPreview, String> {
        let pic = picture::picture(raw)
            .map_err(|e| format!("Galamay could not prepare the picture: {e}."))?;
        let thumb = picture::thumbnail(&pic.png)
            .map_err(|e| format!("Galamay could not prepare the preview: {e}."))?;
        let what = clip_chars(&what, MAX_IMAGE_WHAT_CHARS);
        let preview = ImagePreview {
            mime: "image/png".to_owned(),
            data: thumb,
            width: pic.width,
            height: pic.height,
            bytes: pic.png.len() as u64,
            what: what.clone(),
        };
        self.put(
            card,
            Held::Image {
                png: Arc::new(pic.png),
                width: pic.width,
                height: pic.height,
                what,
                original: pic.original,
            },
        );
        Ok(ExtraPreview {
            kind: ExtraKind::Screen,
            text: None,
            text_chars: None,
            text_complete: true,
            image: Some(preview),
            choose_window: false,
        })
    }

    /// The windows the user can choose from.
    pub(crate) fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        self.backends.screen.windows()
    }

    /// The user chose `window` for the call held under `card`: its picture
    /// is taken now and becomes what the approval shows.
    pub(crate) fn choose_window(&self, card: &str, window: u32) -> Result<ExtraPreview, String> {
        let choice = self
            .backends
            .screen
            .windows()
            .map_err(|e| format!("Galamay could not list the windows: {e}."))?
            .into_iter()
            .find(|w| w.id == window)
            .ok_or_else(|| "That window is gone. Pick another.".to_owned())?;
        let raw = self
            .backends
            .screen
            .capture_window(window)
            .map_err(|e| format!("Galamay could not take the picture of that window: {e}."))?;
        let what = if choice.app.is_empty() {
            choice.title
        } else {
            format!("{}: {}", choice.app, choice.title)
        };
        self.hold_picture(card, &raw, what)
    }

    /// Runs an extra tool the engine runs, after its approval (when it
    /// needs one) and the node's checks. `arguments` is what the node
    /// normalized; `skip` are folders a program is never taken from.
    pub(crate) fn run(
        &self,
        card: &str,
        tool: &str,
        arguments: &Value,
        skip: &[PathBuf],
    ) -> RunOutput {
        match tool {
            "sys.info" => RunOutput {
                ok: true,
                body: report::render(
                    &self.backends.system.facts(),
                    &report::TOOLS
                        .iter()
                        .map(|t| ((*t).to_owned(), self.backends.system.tool_version(t, skip)))
                        .collect::<Vec<_>>(),
                ),
                file: None,
            },
            "clipboard.write" => {
                let Some(text) = arguments.get("text").and_then(Value::as_str) else {
                    return fail("The call had no text to put on the clipboard.");
                };
                if text.is_empty() || text.chars().count() > CLIPBOARD_MAX_CHARS {
                    return fail("The text is empty or too long for the clipboard.");
                }
                match self.backends.clipboard.write_text(text) {
                    Ok(()) => RunOutput {
                        ok: true,
                        body: format!("Put {} characters on the clipboard.", text.chars().count()),
                        file: None,
                    },
                    Err(e) => fail(format!("The clipboard could not be written: {e}.")),
                }
            }
            "clipboard.read" => match self.take(card) {
                Some(Held::Text(text)) => {
                    if text.is_empty() {
                        return RunOutput {
                            ok: true,
                            body: "The clipboard holds no text.".to_owned(),
                            file: None,
                        };
                    }
                    let total = text.chars().count();
                    let mut body = clip_chars(&text, CLIPBOARD_READ_CHARS);
                    if total > CLIPBOARD_READ_CHARS {
                        body.push_str(&format!(
                            "\n[cut: the clipboard holds {total} characters; the first {CLIPBOARD_READ_CHARS} are shown]"
                        ));
                    }
                    RunOutput {
                        ok: true,
                        body,
                        file: None,
                    }
                }
                _ => fail(
                    "The clipboard text the user was shown is no longer held, so nothing was read. Ask again.",
                ),
            },
            "screen.capture" => match self.take(card) {
                Some(Held::Image {
                    png,
                    width,
                    height,
                    what,
                    original,
                }) => {
                    let mut body = format!(
                        "Picture of {what}: {width} by {height} pixels, {}.",
                        size_words(png.len() as u64)
                    );
                    if let Some((w, h)) = original {
                        body.push_str(&format!(" It was scaled down from {w} by {h}."));
                    }
                    RunOutput {
                        ok: true,
                        body,
                        file: Some(NewFile {
                            stem: "screenshot".to_owned(),
                            mime: "image/png".to_owned(),
                            ext: None,
                            bytes: png.as_ref().clone(),
                        }),
                    }
                }
                _ => fail(
                    "No picture was chosen and shown to the user, so nothing was sent. Ask again.",
                ),
            },
            _ => fail("This extra tool is not run here."),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod fakes {
    //! Fakes for the clipboard, the screen and the machine.
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A clipboard held in memory.
    #[derive(Default)]
    pub struct FakeClipboard {
        pub text: Mutex<Option<String>>,
        pub reads: AtomicUsize,
        pub writes: AtomicUsize,
        pub broken: std::sync::atomic::AtomicBool,
    }

    impl Clipboard for FakeClipboard {
        fn read_text(&self) -> Result<Option<String>, String> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.broken.load(Ordering::SeqCst) {
                return Err("the fake clipboard is broken".into());
            }
            Ok(self.text.lock().unwrap().clone())
        }
        fn write_text(&self, text: &str) -> Result<(), String> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            *self.text.lock().unwrap() = Some(text.to_owned());
            Ok(())
        }
    }

    /// Screens and windows that are plain colours.
    pub struct FakeScreen {
        pub screens: u32,
        pub windows: Vec<WindowChoice>,
        pub captures: AtomicUsize,
    }

    impl Default for FakeScreen {
        fn default() -> Self {
            Self {
                screens: 2,
                windows: vec![
                    WindowChoice {
                        id: 7,
                        title: "Notes".into(),
                        app: "editor".into(),
                    },
                    WindowChoice {
                        id: 9,
                        title: "Bank".into(),
                        app: "browser".into(),
                    },
                ],
                captures: AtomicUsize::new(0),
            }
        }
    }

    fn colour(w: u32, h: u32, c: u8) -> RawImage {
        RawImage {
            width: w,
            height: h,
            rgba: [c, c / 2, 255 - c, 255].repeat((w * h) as usize),
        }
    }

    impl ScreenSource for FakeScreen {
        fn screen_count(&self) -> Result<u32, String> {
            Ok(self.screens)
        }
        fn capture_screen(&self, n: u32) -> Result<RawImage, String> {
            self.captures.fetch_add(1, Ordering::SeqCst);
            Ok(colour(320, 200, (n * 40) as u8))
        }
        fn windows(&self) -> Result<Vec<WindowChoice>, String> {
            Ok(self.windows.clone())
        }
        fn capture_window(&self, id: u32) -> Result<RawImage, String> {
            self.captures.fetch_add(1, Ordering::SeqCst);
            Ok(colour(160, 100, id as u8))
        }
    }

    /// A machine with fixed facts and tools.
    pub struct FakeSystem {
        pub tools: Vec<(&'static str, &'static str)>,
    }

    impl SystemSource for FakeSystem {
        fn facts(&self) -> SystemFacts {
            SystemFacts {
                os_name: Some("TestOS".into()),
                os_version: Some("1.2".into()),
                arch: "x86_64".into(),
                cpu_model: Some("Test CPU".into()),
                physical_cores: Some(4),
                logical_cores: 8,
                memory_total: 16 * 1024 * 1024 * 1024,
                memory_free: 4 * 1024 * 1024 * 1024,
                disks: vec![DiskFact {
                    mount: "C:".into(),
                    total: 500_000_000_000,
                    free: 120_000_000_000,
                }],
            }
        }
        fn tool_version(&self, tool: &str, _: &[PathBuf]) -> Option<String> {
            self.tools
                .iter()
                .find(|(n, _)| *n == tool)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    /// Fake backends and handles to look at them.
    pub fn backends() -> (ExtraBackends, Arc<FakeClipboard>, Arc<FakeScreen>) {
        let clip = Arc::new(FakeClipboard::default());
        let screen = Arc::new(FakeScreen::default());
        (
            ExtraBackends {
                clipboard: clip.clone(),
                screen: screen.clone(),
                system: Arc::new(FakeSystem {
                    tools: vec![("git", "git version 2.40.0"), ("node", "v20.1.0")],
                }),
            },
            clip,
            screen,
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::fakes::*;
    use super::*;
    use std::sync::atomic::Ordering;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn nothing_is_on_by_default_and_the_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), ExtraTools::default());
        let on = ExtraTools {
            clipboard: true,
            ..ExtraTools::default()
        };
        save(dir.path(), &on).unwrap();
        assert_eq!(load(dir.path()), on);
        std::fs::write(dir.path().join(EXTRA_TOOLS_FILE), "garbage").unwrap();
        assert_eq!(load(dir.path()), ExtraTools::default());
    }

    #[test]
    fn unavailable_backends_refuse_instead_of_touching_the_system() {
        let s = ExtraState::new(ExtraBackends::unavailable());
        assert!(s.prepare("t:1:c1", "clipboard.read", &Map::new()).is_err());
        assert!(
            s.prepare(
                "t:1:c1",
                "screen.capture",
                &map(serde_json::json!({"target": "screen 1"}))
            )
            .is_err()
        );
        assert!(
            !s.run(
                "t:1:c1",
                "clipboard.write",
                &serde_json::json!({"text": "x"}),
                &[]
            )
            .ok
        );
    }

    #[test]
    fn a_read_hands_over_exactly_the_text_the_user_was_shown() {
        let (b, clip, _) = backends();
        *clip.text.lock().unwrap() = Some("first".into());
        let s = ExtraState::new(b);
        let p = s
            .prepare("t:1:c1", "clipboard.read", &Map::new())
            .unwrap()
            .unwrap();
        assert_eq!(p.text.as_deref(), Some("first"));
        assert_eq!(p.text_chars, Some(5));
        // The clipboard changes after the approval was offered.
        *clip.text.lock().unwrap() = Some("second".into());
        let r = s.run("t:1:c1", "clipboard.read", &Value::Null, &[]);
        assert!(r.ok);
        assert_eq!(r.body, "first");
        // Held once: a second run has nothing.
        assert!(!s.run("t:1:c1", "clipboard.read", &Value::Null, &[]).ok);
    }

    #[test]
    fn a_long_clipboard_is_cut_for_the_ai_and_says_how_long_it_is() {
        let (b, clip, _) = backends();
        *clip.text.lock().unwrap() = Some("a".repeat(7_000));
        let s = ExtraState::new(b);
        let p = s
            .prepare("t:1:c1", "clipboard.read", &Map::new())
            .unwrap()
            .unwrap();
        assert!(!p.text_complete);
        assert_eq!(p.text_chars, Some(7_000));
        let r = s.run("t:1:c1", "clipboard.read", &Value::Null, &[]);
        assert!(r.body.contains("holds 7000 characters"), "{}", r.body);
        assert!(r.body.starts_with(&"a".repeat(6_000)));
    }

    #[test]
    fn an_empty_clipboard_is_offered_and_answers_that_it_holds_no_text() {
        let (b, _, _) = backends();
        let s = ExtraState::new(b);
        let p = s
            .prepare("t:1:c1", "clipboard.read", &Map::new())
            .unwrap()
            .unwrap();
        assert_eq!(p.text, None);
        assert_eq!(p.text_chars, Some(0));
        assert_eq!(
            s.run("t:1:c1", "clipboard.read", &Value::Null, &[]).body,
            "The clipboard holds no text."
        );
    }

    #[test]
    fn a_write_changes_the_clipboard_only_when_run() {
        let (b, clip, _) = backends();
        let s = ExtraState::new(b);
        let args = map(serde_json::json!({"text": "hello"}));
        let p = s
            .prepare("t:1:c1", "clipboard.write", &args)
            .unwrap()
            .unwrap();
        assert_eq!(p.text_chars, Some(5));
        assert_eq!(clip.writes.load(Ordering::SeqCst), 0);
        let r = s.run(
            "t:1:c1",
            "clipboard.write",
            &serde_json::json!({"text": "hello"}),
            &[],
        );
        assert!(r.ok, "{}", r.body);
        assert_eq!(clip.text.lock().unwrap().as_deref(), Some("hello"));
        assert!(
            !s.run("t:1:c1", "clipboard.write", &serde_json::json!({}), &[])
                .ok
        );
    }

    #[test]
    fn a_screen_capture_sends_the_picture_that_was_previewed() {
        let (b, _, screen) = backends();
        let s = ExtraState::new(b);
        let p = s
            .prepare(
                "t:1:c1",
                "screen.capture",
                &map(serde_json::json!({"target": "screen 2"})),
            )
            .unwrap()
            .unwrap();
        let img = p.image.unwrap();
        assert_eq!((img.width, img.height), (320, 200));
        assert_eq!(img.what, "Screen 2");
        assert_eq!(screen.captures.load(Ordering::SeqCst), 1);
        let r = s.run("t:1:c1", "screen.capture", &Value::Null, &[]);
        assert!(r.ok, "{}", r.body);
        assert!(r.body.contains("320 by 200 pixels"), "{}", r.body);
        let f = r.file.unwrap();
        assert_eq!(f.mime, "image/png");
        assert_eq!(f.bytes.len() as u64, img.bytes);
        assert_eq!(
            screen.captures.load(Ordering::SeqCst),
            1,
            "no second capture at run time"
        );
    }

    #[test]
    fn a_screen_that_does_not_exist_and_a_window_title_are_refused() {
        let (b, _, screen) = backends();
        let s = ExtraState::new(b);
        let e = s
            .prepare(
                "t:1:c1",
                "screen.capture",
                &map(serde_json::json!({"target": "screen 3"})),
            )
            .unwrap_err();
        assert!(e.contains("has 2"), "{e}");
        for target in ["window: Bank", "Bank", "screen 0"] {
            assert!(
                s.prepare(
                    "t:1:c1",
                    "screen.capture",
                    &map(serde_json::json!({"target": target}))
                )
                .is_err(),
                "{target}"
            );
        }
        assert_eq!(screen.captures.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_window_is_picked_by_the_user_and_then_previewed() {
        let (b, _, screen) = backends();
        let s = ExtraState::new(b);
        let p = s
            .prepare(
                "t:1:c1",
                "screen.capture",
                &map(serde_json::json!({"target": "window"})),
            )
            .unwrap()
            .unwrap();
        assert!(p.choose_window && p.image.is_none());
        assert_eq!(screen.captures.load(Ordering::SeqCst), 0);
        // Run before any choice: nothing was shown, nothing is sent.
        assert!(!s.run("t:1:c1", "screen.capture", &Value::Null, &[]).ok);
        assert!(s.choose_window("t:1:c1", 12345).is_err());
        let p = s.choose_window("t:1:c1", 9).unwrap();
        assert_eq!(p.image.as_ref().unwrap().what, "browser: Bank");
        assert!(!p.choose_window);
        assert!(
            s.run("t:1:c1", "screen.capture", &Value::Null, &[])
                .file
                .is_some()
        );
    }

    #[test]
    fn held_content_is_dropped_with_its_task_and_is_limited() {
        let (b, clip, _) = backends();
        *clip.text.lock().unwrap() = Some("x".into());
        let s = ExtraState::new(b);
        s.prepare("t1:1:c1", "clipboard.read", &Map::new()).unwrap();
        s.prepare("t10:1:c1", "clipboard.read", &Map::new())
            .unwrap();
        s.forget_task("t1");
        assert!(!s.run("t1:1:c1", "clipboard.read", &Value::Null, &[]).ok);
        assert!(s.run("t10:1:c1", "clipboard.read", &Value::Null, &[]).ok);
        for i in 0..20 {
            s.prepare(&format!("t:1:c{i}"), "clipboard.read", &Map::new())
                .unwrap();
        }
        assert!(!s.run("t:1:c0", "clipboard.read", &Value::Null, &[]).ok);
        assert!(s.run("t:1:c19", "clipboard.read", &Value::Null, &[]).ok);
    }

    #[test]
    fn sys_info_lists_tools_found_and_not_found() {
        let (b, _, _) = backends();
        let s = ExtraState::new(b);
        let r = s.run("t:1:c1", "sys.info", &Value::Null, &[]);
        assert!(r.ok);
        assert!(r.body.contains("TestOS 1.2"), "{}", r.body);
        assert!(r.body.contains("git version 2.40.0"), "{}", r.body);
        assert!(r.body.contains("not found: python, cargo"), "{}", r.body);
    }

    /// A screen whose parts fail as the test says.
    struct Awkward {
        /// Why no single window can be taken here, if so.
        unsupported: Option<&'static str>,
        /// What the capture of a window gives.
        window: Result<(u32, u32), &'static str>,
    }

    impl ScreenSource for Awkward {
        fn screen_count(&self) -> Result<u32, String> {
            Ok(1)
        }
        fn capture_screen(&self, _: u32) -> Result<RawImage, String> {
            Err("the screen is locked".into())
        }
        fn windows(&self) -> Result<Vec<WindowChoice>, String> {
            Ok(vec![WindowChoice {
                id: 3,
                title: "Plain title".into(),
                app: String::new(),
            }])
        }
        fn capture_window(&self, _: u32) -> Result<RawImage, String> {
            let (width, height) = self.window?;
            Ok(RawImage {
                width,
                height,
                rgba: vec![128; (width * height * 4) as usize],
            })
        }
        fn windows_unsupported(&self) -> Option<String> {
            self.unsupported.map(str::to_owned)
        }
    }

    fn awkward(screen: Awkward) -> ExtraState {
        ExtraState::new(ExtraBackends {
            screen: Arc::new(screen),
            ..ExtraBackends::default()
        })
    }

    fn refused(s: &ExtraState, target: Value) -> String {
        let args = map(serde_json::json!({ "target": target }));
        s.prepare("t:1:c1", "screen.capture", &args).err().unwrap()
    }

    #[test]
    fn a_picture_that_cannot_be_taken_says_why() {
        let s = awkward(Awkward {
            unsupported: Some("only the whole screen can be taken here"),
            window: Err("it is minimised"),
        });
        // Without a target it is the first screen.
        let why = s
            .prepare("t:1:c1", "screen.capture", &Map::new())
            .err()
            .unwrap();
        assert!(
            why.contains("could not take the picture: the screen is locked"),
            "{why}"
        );
        assert_eq!(
            refused(&s, "window".into()),
            "Only the whole screen can be taken here."
        );
        let why = s.choose_window("t:1:c1", 3).err().unwrap();
        assert!(why.contains("of that window: it is minimised"), "{why}");
        assert!(s.choose_window("t:1:c1", 4).err().unwrap().contains("gone"));
        assert_eq!(sentence("done already."), "Done already.");

        let empty = awkward(Awkward {
            unsupported: None,
            window: Ok((0, 0)),
        });
        let why = empty.choose_window("t:1:c1", 3).err().unwrap();
        assert!(why.contains("could not prepare the picture"), "{why}");

        let gone = ExtraState::new(ExtraBackends::unavailable());
        let why = gone.choose_window("t:1:c1", 3).err().unwrap();
        assert!(why.contains("could not list the windows"), "{why}");
        assert!(gone.windows().is_err());
    }

    #[test]
    fn a_large_window_is_scaled_down_and_said_so_and_a_nameless_program_is_left_out() {
        let s = awkward(Awkward {
            unsupported: None,
            window: Ok((5_000, 40)),
        });
        let p = s.choose_window("t:1:c1", 3).unwrap();
        assert_eq!(p.image.unwrap().what, "Plain title");
        let r = s.run("t:1:c1", "screen.capture", &Value::Null, &[]);
        assert!(r.ok && r.file.is_some());
        assert!(r.body.contains("scaled down from 5000 by 40"), "{}", r.body);
    }

    #[test]
    fn what_cannot_be_run_or_kept_fails_with_its_reason() {
        let (b, clip, _) = backends();
        let s = ExtraState::new(b);
        let long = "x".repeat(CLIPBOARD_MAX_CHARS + 1);
        for args in [
            serde_json::json!({}),
            serde_json::json!({"text": ""}),
            serde_json::json!({ "text": long }),
        ] {
            assert!(!s.run("t:1:c1", "clipboard.write", &args, &[]).ok);
        }
        assert_eq!(clip.writes.load(Ordering::SeqCst), 0);
        assert!(
            s.prepare("t:1:c1", "sys.info", &Map::new())
                .unwrap()
                .is_none()
        );
        assert!(!s.run("t:1:c1", "no.such", &Value::Null, &[]).ok);
        // Nothing is reached by the backends that stand in for none.
        let none = ExtraState::new(ExtraBackends::default());
        let info = none.run("t:1:c1", "sys.info", &Value::Null, &[]);
        assert!(
            info.ok && info.body.contains("not found: "),
            "{}",
            info.body
        );

        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(EXTRA_TOOLS_FILE).join("in-the-way")).unwrap();
        let why = save(dir.path(), &ExtraTools::default()).unwrap_err();
        assert!(why.contains("could not be saved"), "{why}");
    }
}

#[cfg(test)]
mod rest_tests;

//! The extra tools (section 6, "Extra tools"): system information, the
//! clipboard and screenshots. They are off until the user switches them on in
//! the app, the clipboard and screen tools ask in every mode, and everything
//! reaches the system through fakes here: no test touches the real
//! clipboard, screen or machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, Clipboard, DecidedCall, DiskFact, ExtraBackends, ExtraTools, RawImage,
    Remember, ScreenSource, SystemFacts, SystemSource, WindowChoice,
};
use serde_json::{Value, json};

#[derive(Default)]
struct Clip {
    text: Mutex<Option<String>>,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

impl Clipboard for Clip {
    fn read_text(&self) -> Result<Option<String>, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Ok(self.text.lock().unwrap().clone())
    }
    fn write_text(&self, text: &str) -> Result<(), String> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        *self.text.lock().unwrap() = Some(text.to_owned());
        Ok(())
    }
}

#[derive(Default)]
struct Screen {
    captures: AtomicUsize,
    /// While set, a capture takes its time.
    slow: AtomicBool,
}

fn pixels(w: u32, h: u32, c: u8) -> RawImage {
    RawImage {
        width: w,
        height: h,
        rgba: [c, 255 - c, c / 2, 255].repeat((w * h) as usize),
    }
}

impl ScreenSource for Screen {
    fn screen_count(&self) -> Result<u32, String> {
        Ok(2)
    }
    fn capture_screen(&self, n: u32) -> Result<RawImage, String> {
        self.captures.fetch_add(1, Ordering::SeqCst);
        while self.slow.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(pixels(400, 250, (n * 50) as u8))
    }
    fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        Ok(vec![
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
        ])
    }
    fn capture_window(&self, id: u32) -> Result<RawImage, String> {
        self.captures.fetch_add(1, Ordering::SeqCst);
        Ok(pixels(200, 120, id as u8))
    }
}

struct Machine;

impl SystemSource for Machine {
    fn facts(&self) -> SystemFacts {
        SystemFacts {
            os_name: Some("TestOS".into()),
            os_version: Some("1.2".into()),
            arch: "x86_64".into(),
            cpu_model: Some("Test CPU".into()),
            physical_cores: Some(4),
            logical_cores: 8,
            memory_total: 16 << 30,
            memory_free: 4 << 30,
            disks: vec![DiskFact {
                mount: "C:\\".into(),
                total: 500 << 30,
                free: 100 << 30,
            }],
        }
    }
    fn tool_version(&self, tool: &str, _skip: &[PathBuf]) -> Option<String> {
        (tool == "git").then(|| "git version 2.40.0".to_owned())
    }
}

struct Fakes {
    clip: Arc<Clip>,
    screen: Arc<Screen>,
}

fn fakes() -> (ExtraBackends, Fakes) {
    let clip = Arc::new(Clip::default());
    let screen = Arc::new(Screen::default());
    (
        ExtraBackends {
            clipboard: clip.clone(),
            screen: screen.clone(),
            system: Arc::new(Machine),
        },
        Fakes { clip, screen },
    )
}

const ALL_ON: ExtraTools = ExtraTools {
    sys_info: true,
    sqlite: true,
    clipboard: true,
    screen: true,
};

fn call(id: &str, tool: &str, args: Value) -> Value {
    json!([{"id": id, "tool": tool, "args": args}])
}

/// The waiting calls the app was shown, by id.
async fn app_calls(env: &Env) -> Vec<galamay_engine::CallPreview> {
    env.engine()
        .pending_approvals()
        .await
        .unwrap()
        .into_iter()
        .flat_map(|p| p.calls)
        .collect()
}

async fn decided(env: &Env, task: &str, p: &galamay_engine::CallPreview, allow: bool) {
    env.engine()
        .decide(
            task,
            vec![DecidedCall {
                call_id: p.call_id.clone(),
                preview: p.preview,
            }],
            allow,
            Remember::Once,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn every_extra_tool_is_off_until_the_user_turns_it_on() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.grant(Access::ReadWrite).await;
    assert_eq!(env.engine().extra_tools(), ExtraTools::default());
    let mut c = env.session().await;
    let ins = c.chat_ready(1).await;
    let text = ins["text"].as_str().unwrap();
    for t in [
        "sys.info",
        "sqlite.query",
        "clipboard.read",
        "screen.capture",
    ] {
        assert!(!text.contains(t), "{t} is listed while off");
    }
    // The folder's path is in the block; how long it is depends on the computer.
    let path = env.at("").chars().count();
    let n = text.chars().count();
    assert!(n <= 5_600 + path, "{n}, the path {path}");
    for (id, tool, args) in [
        ("a", "sys.info", json!({})),
        ("b", "sqlite.schema", json!({"path": env.at("x.db")})),
        ("c", "clipboard.read", json!({})),
        ("d", "clipboard.write", json!({"text": "x"})),
        ("e", "screen.capture", json!({"target": "screen 1"})),
    ] {
        let st = c.step(1, 1, call(id, tool, args)).await;
        let t = st["text"].as_str().unwrap();
        assert_eq!(status_of(t, id), "blocked", "{tool}: {t}");
        assert!(result_of(t, id).contains("Extra tools"), "{t}");
    }
    assert_eq!(f.clip.reads.load(Ordering::SeqCst), 0);
    assert_eq!(f.clip.writes.load(Ordering::SeqCst), 0);
    assert_eq!(f.screen.captures.load(Ordering::SeqCst), 0);
    env.stop().await;
}

#[tokio::test]
async fn the_switches_list_the_tools_and_are_kept_across_a_restart() {
    let (b, _) = fakes();
    let mut env = Env::with_extras(b).await;
    let mut c = env.ready(1).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let ins = c
        .expect("new instructions", |v| {
            v["type"] == "instructions" && v["text"].as_str().unwrap().contains("sys.info")
        })
        .await;
    let text = ins["text"].as_str().unwrap();
    for t in [
        "sys.info",
        "sqlite.query",
        "sqlite.schema",
        "clipboard.read",
        "clipboard.write",
        "screen.capture",
    ] {
        assert!(text.contains(t), "{t} missing");
    }
    drop(c);
    env.restart().await;
    assert_eq!(env.engine().extra_tools(), ALL_ON);
    env.engine()
        .set_extra_tools(ExtraTools::default())
        .await
        .unwrap();
    env.restart().await;
    assert_eq!(env.engine().extra_tools(), ExtraTools::default());
    env.stop().await;
}

#[tokio::test]
async fn sys_info_needs_no_approval_and_says_nothing_about_the_user() {
    let (b, _) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c.step(1, 1, call("a", "sys.info", json!({}))).await;
    let t = st["text"].as_str().unwrap();
    assert_eq!(status_of(t, "a"), "ok", "{t}");
    let r = result_of(t, "a");
    for want in ["TestOS 1.2", "Test CPU", "git version 2.40.0", "C:"] {
        assert!(r.contains(want), "{want}: {r}");
    }
    if let Some(user) = std::env::var_os("USERNAME").or_else(|| std::env::var_os("USER")) {
        let user = user.to_string_lossy().to_string();
        if user.len() > 3 {
            assert!(!r.to_lowercase().contains(&user.to_lowercase()), "{r}");
        }
    }
    env.stop().await;
}

/// Every approval mode, Auto and Bypass included, still asks.
#[tokio::test]
async fn the_clipboard_and_the_screen_ask_in_every_mode() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    *f.clip.text.lock().unwrap() = Some("hello".into());
    let mut c = env.ready(1).await;
    let mut turn = 0;
    for mode in [
        ApprovalMode::Manual,
        ApprovalMode::AcceptEdits,
        ApprovalMode::Auto,
        ApprovalMode::Bypass,
    ] {
        env.engine().set_mode(mode).await.unwrap();
        for (tool, args) in [
            ("clipboard.read", json!({})),
            ("clipboard.write", json!({"text": "t"})),
            ("screen.capture", json!({"target": "screen 1"})),
        ] {
            turn += 1;
            c.calls(1, turn, call("x", tool, args)).await;
            let ap = c.approval(1).await;
            assert_eq!(ap["calls"][0]["call_id"], "x", "{mode:?} {tool}");
            let task = ap["task"].as_str().unwrap().to_owned();
            // Deny, so the next call can start.
            let id = c.decide(&task, &["x"], false, "once").await;
            let _ = id;
            let st = c.send_text(1).await;
            c.deliver(&st).await;
            assert_eq!(
                status_of(st["text"].as_str().unwrap(), "x"),
                "denied",
                "{mode:?} {tool}: {st}"
            );
        }
    }
    assert_eq!(f.clip.writes.load(Ordering::SeqCst), 0);
    env.stop().await;
}

#[tokio::test]
async fn a_clipboard_read_shows_the_text_first_and_sends_exactly_that_masked() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    *f.clip.text.lock().unwrap() = Some("name = demo\nAPI_TOKEN=abcdefgh12345678\n".into());
    let mut c = env.ready(1).await;
    c.calls(1, 1, call("r", "clipboard.read", json!({}))).await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    // The extension gets no clipboard text, and cannot allow this call.
    assert!(ap["calls"][0].get("extra").is_none(), "{ap}");
    let id = c.decide(&task, &["r"], true, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], id.as_str());
    assert!(
        e["message"].as_str().unwrap().contains("Galamay app"),
        "{e}"
    );
    // The app was shown the text.
    let shown = app_calls(&env).await;
    assert_eq!(shown.len(), 1);
    let extra = shown[0].extra.as_ref().unwrap();
    assert!(extra.text.as_deref().unwrap().contains("name = demo"));
    // The clipboard changes after it was shown.
    *f.clip.text.lock().unwrap() = Some("something else".into());
    decided(&env, &task, &shown[0], true).await;
    let st = c.send_text(1).await;
    let t = st["text"].as_str().unwrap();
    assert_eq!(status_of(t, "r"), "ok", "{t}");
    let r = result_of(t, "r");
    assert!(r.contains("name = demo"), "{r}");
    assert!(
        r.contains("[masked by Galamay]") && !r.contains("abcdefgh12345678"),
        "{r}"
    );
    assert!(!r.contains("something else"), "{r}");
    env.stop().await;
}

#[tokio::test]
async fn a_clipboard_write_shows_the_exact_text_and_is_never_remembered() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        call(
            "w",
            "clipboard.write",
            json!({"text": "line one\nline two"}),
        ),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    let shown = app_calls(&env).await;
    let ext = shown[0].external.as_ref().unwrap();
    assert!(ext.arguments.contains("line one"), "{:?}", ext.arguments);
    assert!(ext.arguments.contains("line two"), "{:?}", ext.arguments);
    assert_eq!(shown[0].extra.as_ref().unwrap().text_chars, Some(17));
    assert_eq!(f.clip.writes.load(Ordering::SeqCst), 0);
    // Not for the rest of the task.
    let e = env
        .engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "w".into(),
                preview: shown[0].preview,
            }],
            true,
            Remember::Task,
        )
        .await;
    assert!(e.is_err());
    assert_eq!(f.clip.writes.load(Ordering::SeqCst), 0);
    decided(&env, &task, &shown[0], true).await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "w"), "ok", "{st}");
    assert_eq!(
        f.clip.text.lock().unwrap().as_deref(),
        Some("line one\nline two")
    );
    env.stop().await;
}

#[tokio::test]
async fn a_clipboard_write_over_the_cap_is_refused_before_asking() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            call("w", "clipboard.write", json!({"text": "x".repeat(100_001)})),
        )
        .await;
    assert_eq!(
        status_of(st["text"].as_str().unwrap(), "w"),
        "blocked",
        "{st}"
    );
    assert_eq!(f.clip.writes.load(Ordering::SeqCst), 0);
    env.stop().await;
}

#[tokio::test]
async fn a_screen_capture_shows_the_picture_and_attaches_exactly_that() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        call("s", "screen.capture", json!({"target": "screen 2"})),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    assert!(
        ap["calls"][0].get("extra").is_none(),
        "no picture to the extension"
    );
    let shown = app_calls(&env).await;
    let img = shown[0].extra.as_ref().unwrap().image.as_ref().unwrap();
    assert_eq!((img.width, img.height), (400, 250));
    assert_eq!(img.what, "Screen 2");
    assert!(!img.data.is_empty());
    assert_eq!(f.screen.captures.load(Ordering::SeqCst), 1);
    // The extension may not allow it.
    c.decide(&task, &["s"], true, "once").await;
    c.error("not_waiting").await;
    decided(&env, &task, &shown[0], true).await;
    let st = c.send_text(1).await;
    let t = st["text"].as_str().unwrap();
    assert_eq!(status_of(t, "s"), "ok", "{t}");
    assert!(result_of(t, "s").contains("400 by 250 pixels"), "{t}");
    assert_eq!(st["attachments"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!(st["attachments"][0]["mime"], "image/png");
    assert_eq!(
        f.screen.captures.load(Ordering::SeqCst),
        1,
        "no second capture"
    );
    env.stop().await;
}

/// Waits until `n` captures have begun, without the test's own thread
/// standing still.
async fn begun(f: &Fakes, n: usize) {
    for _ in 0..1000 {
        if f.screen.captures.load(Ordering::SeqCst) >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no capture began");
}

#[tokio::test]
async fn a_slow_capture_does_not_hold_up_the_engine() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    f.screen.slow.store(true, Ordering::SeqCst);
    c.calls(
        1,
        1,
        call("s", "screen.capture", json!({"target": "screen 1"})),
    )
    .await;
    begun(&f, 1).await;
    // The engine still answers the app and works for another chat.
    tokio::time::timeout(Duration::from_secs(10), async {
        assert!(app_calls(&env).await.is_empty(), "nothing is offered yet");
        c.chat_ready(2).await;
        c.calls(2, 1, call("i", "sys.info", json!({}))).await;
        let st = c.send_text(2).await;
        assert_eq!(status_of(st["text"].as_str().unwrap(), "i"), "ok");
    })
    .await
    .expect("the engine waited for the capture");
    f.screen.slow.store(false, Ordering::SeqCst);
    c.approval(1).await;
    let shown = app_calls(&env).await;
    assert!(shown[0].extra.as_ref().unwrap().image.is_some());
    assert_eq!(f.screen.captures.load(Ordering::SeqCst), 1);
    env.stop().await;
}

#[tokio::test]
async fn a_task_ended_during_a_capture_offers_nothing() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    f.screen.slow.store(true, Ordering::SeqCst);
    c.calls(
        1,
        1,
        call("s", "screen.capture", json!({"target": "screen 1"})),
    )
    .await;
    begun(&f, 1).await;
    let task = env.engine().tasks().await.unwrap()[0].id.clone();
    env.engine().stop_task(&task).await.unwrap();
    f.screen.slow.store(false, Ordering::SeqCst);
    c.none_of("approval").await;
    assert!(app_calls(&env).await.is_empty());
    env.stop().await;
}

#[tokio::test]
async fn a_window_is_chosen_by_the_user_and_the_approval_changes_with_it() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        call("s", "screen.capture", json!({"target": "window"})),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    let first = app_calls(&env).await.remove(0);
    assert!(first.extra.as_ref().unwrap().choose_window);
    assert!(first.extra.as_ref().unwrap().image.is_none());
    assert_eq!(f.screen.captures.load(Ordering::SeqCst), 0);
    // Allowing before a window is chosen is refused.
    let r = env
        .engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "s".into(),
                preview: first.preview,
            }],
            true,
            Remember::Once,
        )
        .await;
    assert!(r.is_err());
    let windows = env.engine().capture_windows().await.unwrap();
    assert_eq!(windows.len(), 2);
    assert!(env.engine().choose_window(&task, "s", 12345).await.is_err());
    env.engine().choose_window(&task, "s", 9).await.unwrap();
    let second = app_calls(&env).await.remove(0);
    assert_ne!(
        second.preview, first.preview,
        "the token follows the picture"
    );
    assert_eq!(
        second.extra.as_ref().unwrap().image.as_ref().unwrap().what,
        "browser: Bank"
    );
    // The old token no longer decides.
    let old = env
        .engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "s".into(),
                preview: first.preview,
            }],
            true,
            Remember::Once,
        )
        .await;
    assert!(old.is_err());
    decided(&env, &task, &second, true).await;
    let st = c.send_text(1).await;
    let t = st["text"].as_str().unwrap();
    assert_eq!(status_of(t, "s"), "ok", "{t}");
    assert!(result_of(t, "s").contains("200 by 120 pixels"), "{t}");
    env.stop().await;
}

#[tokio::test]
async fn the_ai_cannot_name_a_window_or_a_missing_screen() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    for (i, target) in ["window: Bank", "Bank", "screen 3", "screen 0", "window 9"]
        .into_iter()
        .enumerate()
    {
        let st = c
            .step(
                1,
                i as u64 + 1,
                call("s", "screen.capture", json!({"target": target})),
            )
            .await;
        let t = st["text"].as_str().unwrap();
        assert_eq!(status_of(t, "s"), "blocked", "{target}: {t}");
    }
    assert_eq!(f.screen.captures.load(Ordering::SeqCst), 0);
    env.stop().await;
}

#[tokio::test]
async fn a_screen_capture_is_refused_while_attachments_are_off() {
    let (b, f) = fakes();
    let mut env = Env::with_extras(b).await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    env.engine()
        .set_attachment_settings(galamay_engine::AttachmentSettings {
            long_results_as_file: false,
            ai_attachments: false,
        })
        .await
        .unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            call("s", "screen.capture", json!({"target": "screen 1"})),
        )
        .await;
    let t = st["text"].as_str().unwrap();
    assert_eq!(status_of(t, "s"), "blocked", "{t}");
    assert!(result_of(t, "s").contains("attachments"), "{t}");
    assert_eq!(f.screen.captures.load(Ordering::SeqCst), 0);
    env.stop().await;
}

#[tokio::test]
async fn backends_that_reach_nothing_answer_plainly() {
    let mut env = Env::new().await;
    env.engine().set_extra_tools(ALL_ON).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c.step(1, 1, call("r", "clipboard.read", json!({}))).await;
    let t = st["text"].as_str().unwrap();
    assert_eq!(status_of(t, "r"), "blocked", "{t}");
    assert!(result_of(t, "r").contains("not available"), "{t}");
    env.stop().await;
}

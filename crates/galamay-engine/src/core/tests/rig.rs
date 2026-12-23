//! A core driven by hand: no socket and no timer. The test plays the
//! extension with frames and says when each report of a node job is handled,
//! so the order of things that race in real use is chosen here.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use galamay_node::{Checkpoint, CheckpointHook, NodeOptions};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::broadcast;

use super::super::*;
use crate::clock::ManualClock;
use crate::config::Limits;

/// What the test sets to make something go wrong inside the node.
#[derive(Default)]
pub(in crate::core) struct Faults {
    /// The next operation that passes a checkpoint panics, which leaves the
    /// node unusable, as a crash inside one of its operations would.
    pub poison: AtomicBool,
    /// Runs once at the next checkpoint of this kind.
    at: Mutex<Option<Once>>,
}

type Once = (Checkpoint, Box<dyn FnOnce() + Send>);

impl Faults {
    pub(in crate::core) fn at(&self, point: Checkpoint, f: impl FnOnce() + Send + 'static) {
        *self.at.lock().unwrap() = Some((point, Box::new(f)));
    }

    fn hook(self: Arc<Self>) -> CheckpointHook {
        Arc::new(move |c| {
            let run = {
                let mut at = self.at.lock().unwrap();
                if at.as_ref().is_some_and(|(p, _)| *p == c) {
                    at.take()
                } else {
                    None
                }
            };
            if let Some((_, f)) = run {
                f();
            }
            if self.poison.load(Ordering::SeqCst) {
                panic!("a fault the test asked for");
            }
        })
    }
}

pub(in crate::core) struct Rig {
    pub core: Core,
    pub data: TempDir,
    pub root: TempDir,
    pub clock: Arc<ManualClock>,
    pub faults: Arc<Faults>,
    pub events: broadcast::Receiver<EngineEvent>,
    out: mpsc::Receiver<Outbound>,
    /// Messages read from the session and not yet taken.
    got: VecDeque<Value>,
    /// Keeps the core's own channel open.
    pub tx: Option<mpsc::Sender<CoreMsg>>,
    n: u64,
}

/// Paths as the AI writes them.
pub(in crate::core) fn fwd(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// A `galamay` block with the given calls.
pub(in crate::core) fn block(calls: Value) -> String {
    format!("```galamay\n{}\n```", json!({ "calls": calls }))
}

impl Rig {
    pub(in crate::core) fn new() -> Rig {
        Rig::with(|_| {})
    }

    /// A core over a data folder that `prepare` has filled first.
    pub(in crate::core) fn with(prepare: impl FnOnce(&std::path::Path)) -> Rig {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = data.path();
        prepare(dir);
        let clock = Arc::new(ManualClock::new());
        let faults = Arc::new(Faults::default());
        let opts = NodeOptions {
            checkpoint: Some(faults.clone().hook()),
            ..NodeOptions::default()
        };
        let node = Arc::new(Node::open_with(dir, opts).unwrap().0);
        let (pairing, _) = crate::pairing::Pairing::load(dir);
        let (task_store, _) = crate::taskstore::TaskStore::open(dir);
        let (call_store, _) = CallStore::open(dir);
        let (mode_store, mode, _) = ModeStore::open(dir);
        let (event_tx, events) = broadcast::channel(4096);
        let shared = Arc::new(
            Shared::new(
                clock.clone(),
                Limits::default(),
                // No socket is opened: the port is only a name here.
                1,
                "9.9.9-test".into(),
                pairing,
                task_store,
                event_tx,
            )
            .with_workstyle(crate::workstyle::WorkStyle::open(dir, None)),
        );
        let (procs, _) = Procs::open(dir, shared.clone(), node.clone(), Some(false));
        let (changed, _) = mpsc::unbounded_channel();
        let (mcp, _) = crate::mcp::Mcp::open(dir, "9.9.9-test", changed);
        let (tx, rx) = mpsc::channel(16);
        let (chats, _) = crate::chatctl::ChatControls::open(dir, Some(shared.clone()));
        let (sites, _) = crate::sites::SiteSettings::load(dir);
        let (unattended, _) = crate::unattended::Store::open(dir);
        let core = Core::new(
            shared,
            node,
            rx,
            Duration::from_millis(20),
            "Instructions.".into(),
            call_store,
            (mode_store, mode),
            (procs, false),
            (
                mcp,
                crate::attach::AttachStore::default(),
                (
                    crate::attach::AttachmentSettings::load(dir),
                    crate::safety::SafetySettings::load(dir),
                ),
                crate::todo::Todos::open(dir),
            ),
        )
        .with_controls(chats, sites)
        .with_automatic(super::super::automatic::Auto::new(unattended));
        let (_, out) = mpsc::channel(1);
        Rig {
            core,
            data,
            root,
            clock,
            faults,
            events,
            out,
            got: VecDeque::new(),
            tx: Some(tx),
            n: 0,
        }
    }

    /// Opens a session whose queue holds `queue` frames.
    pub(in crate::core) fn connect_with(&mut self, conn: u64, queue: usize) {
        let (tx, out) = mpsc::channel(queue);
        self.out = out;
        self.got.clear();
        self.core.handle(CoreMsg::SessionOpened {
            conn,
            tx,
            ext_version: "1.2.3".into(),
            say_now: true,
        });
    }

    pub(in crate::core) fn connect(&mut self) {
        self.connect_with(1, 4096);
        self.sent();
    }

    /// A session, and tab 1 showing `chat1`, ready.
    pub(in crate::core) fn ready() -> Rig {
        let mut r = Rig::new();
        r.connect();
        r.chat_ready(1, "chat1");
        r.sent();
        r
    }

    /// The folder granted for reading and writing.
    pub(in crate::core) fn grant(&mut self) {
        self.core
            .node
            .add_scope(&fwd(self.root.path()), galamay_node::Access::ReadWrite)
            .unwrap();
    }

    pub(in crate::core) fn at(&self, rel: &str) -> String {
        format!("{}/{rel}", fwd(self.root.path()))
    }

    pub(in crate::core) fn write(&self, id: &str, rel: &str) -> Value {
        json!({"id": id, "tool": "fs.write", "args": {"path": self.at(rel), "content": "x\n"}})
    }

    pub(in crate::core) fn list(&self, id: &str) -> Value {
        json!({"id": id, "tool": "fs.list", "args": {"path": fwd(self.root.path())}})
    }

    pub(in crate::core) fn id(&mut self) -> MessageId {
        self.n += 1;
        MessageId::new(format!("x{}", self.n)).unwrap()
    }

    /// One frame from the extension, on the open session.
    pub(in crate::core) fn frame(&mut self, message: Value) -> String {
        let id = self.id();
        let name = id.as_str().to_owned();
        let message: ExtensionMessage = serde_json::from_value(message).unwrap();
        self.core.on_frame(Envelope::new(id, message));
        name
    }

    pub(in crate::core) fn chat_ready(&mut self, tab: i64, chat: &str) {
        self.frame(json!({"type": "chat_ready", "tab": tab, "provider": "chatgpt", "chat": chat, "state": "ready"}));
    }

    pub(in crate::core) fn reply(&mut self, tab: i64, turn: u64, text: &str) -> String {
        let chat = self
            .core
            .tabs
            .get(&tab)
            .map_or_else(|| format!("chat{tab}"), |t| t.chat.clone());
        self.frame(json!({"type": "assistant_done", "tab": tab, "chat": chat, "turn": turn, "text": text, "complete": true}))
    }

    pub(in crate::core) fn calls(&mut self, tab: i64, turn: u64, calls: Value) -> String {
        self.reply(tab, turn, &block(calls))
    }

    fn drain(&mut self) {
        while let Ok(out) = self.out.try_recv() {
            let frames = match out {
                Outbound::Text(t) => vec![t],
                Outbound::Batch(f) => f,
                Outbound::Close(_) => Vec::new(),
            };
            for f in frames {
                self.got.push_back(serde_json::from_str(&f).unwrap());
            }
        }
    }

    /// Everything sent to the extension since the last look.
    pub(in crate::core) fn sent(&mut self) -> Vec<Value> {
        self.drain();
        self.got.drain(..).collect()
    }

    /// The messages of one type among those sent since the last look.
    pub(in crate::core) fn sent_of(&mut self, kind: &str) -> Vec<Value> {
        self.sent()
            .into_iter()
            .filter(|v| v["type"] == kind)
            .collect()
    }

    /// The events emitted since the last look.
    pub(in crate::core) fn emitted(&mut self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            out.push(e);
        }
        out
    }

    pub(in crate::core) fn warnings(&mut self) -> Vec<String> {
        self.emitted()
            .into_iter()
            .filter_map(|e| match e {
                EngineEvent::Warning { message } => Some(message),
                _ => None,
            })
            .collect()
    }

    /// The next report of a node job, not yet handled.
    pub(in crate::core) async fn next_job(&mut self) -> JobMsg {
        tokio::time::timeout(Duration::from_secs(60), self.core.job_rx.recv())
            .await
            .expect("no job reported")
            .unwrap()
    }

    /// Handles job reports until a message matching `pred` went out, and
    /// returns it. The others stay to be looked at.
    pub(in crate::core) async fn until(
        &mut self,
        what: &str,
        pred: impl Fn(&Value) -> bool,
    ) -> Value {
        loop {
            self.drain();
            if let Some(i) = self.got.iter().position(&pred) {
                return self.got.remove(i).unwrap();
            }
            let job = tokio::time::timeout(Duration::from_secs(60), self.core.job_rx.recv())
                .await
                .unwrap_or_else(|_| panic!("no {what}; got {:#?}", self.got))
                .unwrap();
            self.core.on_job(job);
        }
    }

    pub(in crate::core) async fn message(&mut self, kind: &str) -> Value {
        self.until(kind, |v| v["type"] == kind).await
    }

    /// The task open in `tab`.
    pub(in crate::core) fn open_task(&self, tab: i64) -> String {
        self.core.tabs[&tab]
            .open_task
            .clone()
            .expect("no open task")
    }

    /// A task whose one write waits for the user's answer.
    pub(in crate::core) async fn waiting_write(&mut self) -> (String, Value) {
        self.grant();
        let call = self.write("w1", "a.txt");
        self.calls(1, 1, json!([call]));
        let approval = self.message("approval").await;
        (approval["task"].as_str().unwrap().to_owned(), approval)
    }

    /// Allows the calls of an approval message.
    pub(in crate::core) fn allow(&mut self, approval: &Value) {
        let calls: Vec<Value> = approval["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| json!({"call_id": c["call_id"], "preview": c["preview"]}))
            .collect();
        self.frame(json!({"type": "decision", "task": approval["task"], "calls": calls, "allow": true, "remember": "once"}));
    }
}

//! The process table without a process: entries are put in by hand, so no
//! program is started. What the AI, the cards and the app are told about
//! them, what a full log or a closed input does, and what is refused.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

use galamay_node::{AllowedBy, NodeOptions, Request};
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::{broadcast, mpsc::unbounded_channel};

struct Rig {
    data: TempDir,
    node: Arc<Node>,
    procs: Procs,
    events: broadcast::Receiver<EngineEvent>,
}

fn shared(dir: &Path) -> (Arc<Shared>, broadcast::Receiver<EngineEvent>) {
    let (pairing, _) = crate::pairing::Pairing::load(dir);
    let (tasks, _) = crate::taskstore::TaskStore::open(dir);
    let (tx, rx) = broadcast::channel(4096);
    let s = Shared::new(
        Arc::new(crate::clock::ManualClock::new()),
        crate::config::Limits::default(),
        // No socket is opened: the port is only a name here.
        1,
        "9.9.9-test".into(),
        pairing,
        tasks,
        tx,
    );
    (Arc::new(s), rx)
}

fn rig_on(data: TempDir) -> Rig {
    let node = Arc::new(
        Node::open_with(data.path(), NodeOptions::default())
            .unwrap()
            .0,
    );
    let (shared, events) = shared(data.path());
    let (procs, _) = Procs::open(data.path(), shared, node.clone(), Some(false));
    Rig {
        data,
        node,
        procs,
        events,
    }
}

fn rig() -> Rig {
    rig_on(tempfile::tempdir().unwrap())
}

impl Rig {
    fn put(&self, p: Proc) {
        let mut st = self.procs.lock();
        st.next = st.next.max(p.n);
        st.procs.insert(p.n, p);
    }

    fn with<T>(&self, n: u64, f: impl FnOnce(&mut Proc) -> T) -> T {
        f(self.procs.lock().procs.get_mut(&n).unwrap())
    }

    fn lines(&self, n: u64, lines: &[&str]) {
        let lines = lines.iter().map(|l| ((*l).to_string(), false)).collect();
        self.procs.add_lines(n, false, lines, 1);
    }

    fn log(&self, n: u64, name: &str) {
        let log = Log::create(self.data.path().join(name), Vec::new());
        self.with(n, |p| p.log = Some(log));
    }

    fn dir(&self) -> PathBuf {
        self.data.path().join(PROCESS_LOG_FOLDER)
    }
}

/// A background process of `chat` that runs.
fn proc(n: u64, chat: &str) -> Proc {
    let now = Instant::now();
    Proc {
        n,
        id: format!("p{n}"),
        chat: chat.into(),
        label: galamay_protocol::wire::ChatLabel::default(),
        tab: 1,
        task: "t".into(),
        step: 1,
        card_id: String::new(),
        program: PathBuf::from("tool"),
        args: vec!["one".into()],
        line: "tool one".into(),
        cwd: std::env::temp_dir(),
        background: true,
        detached: false,
        pid: None,
        started: now,
        origin: now,
        started_wall: SystemTime::now(),
        ended: None,
        exit_code: None,
        could_not_start: None,
        stop_by: None,
        moved_at_wait: None,
        limit: None,
        limit_secs: None,
        restarts: 0,
        deadline: None,
        to_background: false,
        out: Output::default(),
        log: None,
        cursor: 0,
        news_lines: 0,
        news_end: false,
        end_shown: false,
        control: None,
        streams_open: 0,
        input: false,
        stdin: None,
        unended: String::new(),
        shell: None,
    }
}

fn ended(n: u64, chat: &str, code: Option<i64>) -> Proc {
    Proc {
        ended: Some(Instant::now()),
        exit_code: code,
        ..proc(n, chat)
    }
}

fn run(background: bool) -> RunStart {
    RunStart {
        task: "t".into(),
        call_id: "c".into(),
        step: 1,
        program: std::env::temp_dir().join("galamay-no-such-program"),
        args: Vec::new(),
        line: "galamay-no-such-program".into(),
        cwd: std::env::temp_dir(),
        background,
        wait_secs: None,
        until: None,
        stop_at_limit: false,
        limit_secs: None,
        input: false,
        allowed_by: AllowedBy::User,
    }
}

fn context() -> RunContext {
    RunContext {
        chat: "c".into(),
        label: galamay_protocol::wire::ChatLabel::default(),
        tab: 1,
        card_id: String::new(),
        shell: None,
    }
}

#[test]
fn a_line_of_a_log_that_is_not_one_is_not_read_as_output() {
    for bad in [
        "no bar",
        "o| text",
        "o 12| text",
        "o x.1| text",
        "o 1.x| text",
        "q 1.2| text",
    ] {
        assert_eq!(Entry::parse(1, bad), None, "{bad}");
    }
    for (line, err, cont) in [("o+ 1.2| a", false, true), ("e 1.2| a", true, false)] {
        let e = Entry::parse(1, line).unwrap();
        assert_eq!((e.err, e.cont, e.tenths), (err, cont, 12), "{line}");
        assert_eq!(e.log_line(), format!("{line}\n"));
    }
}

#[test]
fn escape_sequences_of_a_terminal_leave_only_the_text() {
    let mut d = Decoder::default();
    // A two character escape, a title ended by ESC backslash, a colour.
    let out = d.feed(b"\x1bMa\x1b]0;t\x1b\\b\x1b[1;31mc\n");
    assert_eq!(out, [("abc".to_string(), false)]);
    // Half a character at the very end is shown as unreadable, not dropped.
    assert!(d.feed(b"x\xc3").is_empty());
    assert!(d.has_partial());
    assert_eq!(d.flush(false), [("x\u{fffd}".to_string(), true)]);
    assert!(!d.has_partial());
    // Bytes that are no text at the start of a chunk.
    assert_eq!(d.feed(b"\xff\n"), [("\u{fffd}".to_string(), false)]);
}

#[test]
fn only_the_start_and_the_end_of_a_very_long_output_stay_in_memory() {
    let mut out = Output::default();
    let text = "y".repeat(1000);
    for n in 1..=700 {
        out.push(Entry {
            n,
            err: false,
            tenths: 0,
            text: text.clone(),
            cont: false,
        });
    }
    assert!(out.tail_chars <= TAIL_CHARS);
    assert_eq!(out.lines, 0, "the caller counts the lines");
    assert_eq!(out.chars, 700 * 1001);
    let kept = out.range(1, 700);
    assert!(kept.len() < 700);
    assert_eq!(kept.first().unwrap().n, 1);
    assert_eq!(kept.last().unwrap().n, 700);
    assert!(out.range(100, 120).is_empty());
}

#[test]
fn the_states_of_an_ended_process_are_said() {
    let mut p = ended(1, "c", None);
    assert_eq!(p.state(), "ended");
    p.stop_by = Some(StopBy::TooMuch);
    assert_eq!(p.state(), "stopped: too much output");
    assert_eq!(StopBy::TooMuch.who(), "limit");
    assert!(p.can_restart());
    p.background = false;
    assert!(!p.can_restart());
    p.moved_at_wait = Some(3);
    assert!(p.can_restart());
    p.shell = Some((
        ShellStart {
            key: ("c".into(), "main".into()),
            args: Vec::new(),
            line: "x".into(),
            env: None,
            state: PathBuf::from("state"),
            shell: "sh".into(),
        },
        Vars::new(),
    ));
    assert!(
        !p.can_restart(),
        "a line of a terminal is run again as a line"
    );
}

#[test]
fn the_card_says_how_a_command_ended_and_shows_its_last_lines() {
    let r = rig();
    assert_eq!(r.procs.card_text(""), None);
    let mut p = ended(1, "c", None);
    p.card_id = "card".into();
    r.put(p);
    // Without a card id nothing is found, although a process has none.
    r.put(proc(2, "c"));
    assert_eq!(r.procs.card_text(""), None);
    for (stop, said) in [
        (
            Some(StopBy::TooMuch),
            "Stopped for too much output after 0 s.",
        ),
        (
            Some(StopBy::Galamay),
            "Ended when Galamay stopped, after 0 s.",
        ),
        (None, "Ended after 0 s."),
    ] {
        r.with(1, |p| p.stop_by = stop);
        assert_eq!(r.procs.card_text("card").as_deref(), Some(said));
    }
    r.with(1, |p| {
        for n in 1..=100 {
            p.out.push(Entry {
                n,
                err: false,
                tenths: 0,
                text: format!("{n:0>100}"),
                cont: false,
            });
        }
    });
    let text = r.procs.card_text("card").unwrap();
    assert!(text.ends_with("100"), "{text}");
    assert!(text.chars().count() <= CARD_TAIL_CHARS + 40);
}

#[test]
fn a_result_names_the_lines_it_leaves_out_also_when_the_last_one_is_too_long_to_show() {
    let r = rig();
    assert_eq!(
        r.procs.run_result(7, None),
        (false, "The process is no longer known.".to_string())
    );
    r.put(proc(1, "c"));
    let long = "z".repeat(EXCERPT_TAIL + 1);
    r.lines(1, &[&long]);
    let (ok, text) = r.procs.run_result(1, Some(&std::env::temp_dir()));
    assert!(!ok);
    assert!(
        text.contains("1 more lines; proc.read p1 reads them"),
        "{text}"
    );
    // The home folder is written as `~`.
    assert!(text.contains("folder: ~"), "{text}");
}

#[test]
fn a_process_that_has_written_too_much_is_stopped_once() {
    let mut r = rig();
    let (control, mut told) = unbounded_channel();
    r.put(Proc {
        control: Some(control),
        ..proc(1, "c")
    });
    r.put(Proc {
        out: Output {
            bytes: OUTPUT_CAP,
            ..Output::default()
        },
        ..proc(2, "c")
    });
    r.with(1, |p| p.out.bytes = OUTPUT_CAP);
    r.lines(1, &["over"]);
    r.lines(1, &["more"]);
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    assert!(told.try_recv().is_err(), "asked once");
    // One with no way to reach it is still marked.
    r.lines(2, &["over"]);
    assert_eq!(r.with(2, |p| p.stop_by), Some(StopBy::TooMuch));
    // Output of a process that is gone is dropped, and nothing is emitted.
    while r.events.try_recv().is_ok() {}
    r.lines(9, &["late"]);
    r.procs.stream_closed(9);
    r.procs.notify_changed(9);
    assert!(r.events.try_recv().is_err());
    r.procs.finish(1, Some(0));
    assert!(
        std::iter::from_fn(|| r.events.try_recv().ok()).any(|e| matches!(
            e,
            EngineEvent::ProcessNotice { what, .. } if what == "p1 was stopped: too much output."
        ))
    );
}

#[test]
fn the_end_of_a_command_reaches_its_card_once() {
    let r = rig();
    let (tx, mut jobs) = mpsc::unbounded_channel();
    r.procs.set_job_tx(tx);
    r.put(Proc {
        card_id: "card".into(),
        ..proc(1, "c")
    });
    r.procs.finish(9, Some(0));
    r.procs.finish(1, Some(0));
    r.procs.finish(1, Some(5));
    let mut ends = 0;
    while let Ok(m) = jobs.try_recv() {
        if let JobMsg::ProcessEnded { card_id, .. } = m {
            assert_eq!(card_id, "card");
            ends += 1;
        }
    }
    assert_eq!(ends, 1);
    assert_eq!(r.with(1, |p| p.exit_code), Some(0));
    assert_eq!(format!("{:?}", r.procs), "Procs { .. }");
}

#[test]
fn settings_that_cannot_be_saved_are_not_taken_over() {
    let r = rig();
    std::fs::create_dir(r.data.path().join(PROCESS_SETTINGS_FILE)).unwrap();
    let why = r
        .procs
        .set_settings(ProcessSettings {
            max_wait_secs: 90,
            ..ProcessSettings::default()
        })
        .unwrap_err();
    assert!(
        why.starts_with("The settings could not be saved: "),
        "{why}"
    );
    assert_eq!(r.procs.settings(), ProcessSettings::default());
}

#[test]
fn a_start_that_cannot_happen_says_why_and_leaves_the_old_run_as_it_was() {
    let r = rig();
    let ctx = context();
    r.put(proc(1, "c"));
    assert_eq!(
        r.procs.restart("p1", &run(true), &ctx),
        Err("p1 is still running.".into())
    );
    assert_eq!(
        r.procs.restart("p9", &run(true), &ctx),
        Err("No process p9.".into())
    );
    // Without the engine's runtime no program is started, and it is said.
    let why = r.procs.start(&run(false), &ctx).unwrap_err();
    assert_eq!(why, "Galamay's engine is not running.");
    assert_eq!(r.with(2, |p| p.state()), format!("could not start: {why}"));
    assert_eq!(
        r.procs.card_text(""),
        None,
        "a process without a card has no card text"
    );
    // A quitting Galamay starts nothing, and an ended process stays listed.
    r.put(ended(5, "c", Some(1)));
    r.procs.lock().closed = true;
    assert_eq!(
        r.procs.restart("p5", &run(true), &ctx),
        Err("Galamay is quitting.".into())
    );
    assert_eq!(r.with(5, |p| p.exit_code), Some(1));
}

#[test]
fn a_restart_goes_on_without_a_log_when_there_was_none_or_none_can_be_made() {
    let r = rig();
    let ctx = context();
    r.put(ended(1, "c", Some(0)));
    let why = r.procs.restart("p1", &run(true), &ctx).unwrap_err();
    assert!(why.contains("not running"), "{why}");
    r.with(2, |p| {
        assert_eq!(p.restarts, 1);
        assert!(p.log.is_none());
        assert_eq!(p.out.lines, 1, "the line that says it started again");
    });
    // The log folder is a file.
    let r = rig();
    std::fs::remove_dir_all(r.dir()).ok();
    std::fs::write(r.dir(), "x").unwrap();
    r.procs.start(&run(true), &ctx).unwrap_err();
    assert!(r.with(1, |p| p.log.is_none()));
}

#[tokio::test]
async fn an_output_or_state_file_that_cannot_be_made_stops_the_start() {
    let r = rig();
    r.procs.lock().settings.on_quit = OnQuit::LeaveRunning;
    std::fs::create_dir_all(r.dir().join(format!("{}-p1.out", r.procs.inner.run_tag))).unwrap();
    let why = r.procs.start(&run(true), &context()).unwrap_err();
    assert!(
        why.starts_with("its output file could not be created"),
        "{why}"
    );

    let taken = r.data.path().join("taken");
    std::fs::create_dir(&taken).unwrap();
    let ctx = RunContext {
        shell: Some(ShellStart {
            key: ("c".into(), "main".into()),
            args: Vec::new(),
            line: "x".into(),
            env: None,
            state: taken,
            shell: "sh".into(),
        }),
        ..context()
    };
    let why = r.procs.start(&run(false), &ctx).unwrap_err();
    assert!(
        why.starts_with("the terminal's state file could not be created"),
        "{why}"
    );
}

#[test]
fn the_folder_of_the_terminals_states_that_cannot_be_made_is_said() {
    let r = rig();
    std::fs::remove_dir_all(r.dir()).ok();
    std::fs::write(r.dir(), "x").unwrap();
    let why = r.procs.state_file().unwrap_err();
    assert!(
        why.starts_with("Galamay's process folder could not be created"),
        "{why}"
    );
}

#[tokio::test]
async fn a_line_without_its_end_is_shown_after_a_pause() {
    use tokio::io::AsyncWriteExt;
    let r = rig();
    r.put(Proc {
        streams_open: 1,
        ..proc(1, "c")
    });
    let (mut near, far) = tokio::io::duplex(64);
    let procs = r.procs.clone();
    let reading = tokio::spawn(async move { procs.read_stream(1, false, far).await });
    near.write_all(b"Password: ").await.unwrap();
    tokio::time::sleep(PARTIAL_AFTER + Duration::from_secs(1)).await;
    assert_eq!(r.with(1, |p| p.out.lines), 1);
    drop(near);
    reading.await.unwrap();
    assert_eq!(r.with(1, |p| (p.out.lines, p.streams_open)), (1, 0));
}

#[tokio::test]
async fn the_output_file_of_a_left_running_process_is_followed_to_its_end() {
    let r = rig();
    r.put(Proc {
        streams_open: 1,
        ..proc(1, "c")
    });
    let file = r.data.path().join("out");
    let procs = r.procs.clone();
    let following = {
        let file = file.clone();
        tokio::spawn(async move { procs.tail_file(1, file).await })
    };
    // Not there yet: nothing, and no end.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(r.with(1, |p| p.out.lines), 0);
    std::fs::write(&file, "one\ntwo").unwrap();
    tokio::time::sleep(PARTIAL_AFTER + Duration::from_millis(900)).await;
    assert_eq!(r.with(1, |p| p.out.lines), 2);
    r.with(1, |p| p.ended = Some(Instant::now()));
    following.await.unwrap();
    assert_eq!(r.with(1, |p| p.streams_open), 0);

    // When Galamay quits, the following ends and the process goes on.
    r.put(Proc {
        streams_open: 1,
        ..proc(2, "c")
    });
    r.procs.lock().closed = true;
    r.procs.clone().tail_file(2, file).await;
    assert_eq!(r.with(2, |p| (p.out.lines, p.streams_open)), (0, 1));
}

#[test]
fn a_wait_ends_at_its_text_its_limit_or_the_tasks_end() {
    let r = rig();
    let go = AtomicBool::new(false);
    let stop = AtomicBool::new(true);
    assert_eq!(r.procs.wait_run(9, None, None, false, &go), Waited::Ended);
    // A background process outlives its task.
    r.put(proc(1, "c"));
    assert_eq!(
        r.procs.wait_run(1, None, None, false, &stop),
        Waited::Running
    );
    assert_eq!(r.with(1, |p| p.stop_by), None);
    // A foreground command whose line holds the text goes on behind.
    r.put(Proc {
        background: false,
        ..proc(2, "c")
    });
    r.lines(2, &["ready"]);
    assert_eq!(
        r.procs.wait_run(2, Some("ready"), None, false, &go),
        Waited::Running
    );
    assert!(r.with(2, |p| p.background));
    // The user moves one to the background.
    r.put(Proc {
        background: false,
        to_background: true,
        ..proc(3, "c")
    });
    assert_eq!(r.procs.wait_run(3, None, None, false, &go), Waited::Running);
    assert!(r.with(3, |p| p.background));
}

#[test]
fn a_command_that_does_not_die_when_stopped_is_waited_for_ten_seconds_only() {
    let r = rig();
    let (control, mut told) = unbounded_channel();
    r.put(Proc {
        background: false,
        control: Some(control),
        deadline: Some(Instant::now()),
        ..proc(1, "c")
    });
    r.put(Proc {
        background: false,
        ..proc(2, "c")
    });
    let began = Instant::now();
    std::thread::scope(|s| {
        // Its wait is over: it is told to stop.
        let limit = s.spawn(|| {
            r.procs
                .wait_run(1, None, None, true, &AtomicBool::new(false))
        });
        // Its task ended; there is nothing to tell it with.
        let task = r
            .procs
            .wait_run(2, None, None, false, &AtomicBool::new(true));
        assert_eq!(task, Waited::Ended);
        assert_eq!(limit.join().unwrap(), Waited::Ended);
    });
    assert!(began.elapsed() >= Duration::from_secs(10));
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    assert_eq!(r.with(1, |p| p.stop_by), Some(StopBy::WaitLimit));
    assert_eq!(r.with(2, |p| p.stop_by), Some(StopBy::TaskEnded));
}

#[test]
fn a_process_that_ignores_a_stop_is_neither_reported_stopped_nor_started_twice() {
    let r = rig();
    let (control, mut told) = unbounded_channel();
    r.put(Proc {
        control: Some(control),
        ..proc(1, "c")
    });
    r.put(proc(2, "c"));
    let text = r.procs.ai_stop("p2", "c", None).unwrap();
    assert!(text.contains("state: running"), "{text}");
    assert_eq!(
        r.procs.stop_for_restart("p1", false),
        Err("p1 did not stop in 5 seconds, so it was not started again.".into())
    );
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    assert_eq!(r.with(1, |p| p.stop_by), Some(StopBy::Ai));
    assert_eq!(
        r.procs.stop_for_restart("p9", true),
        Err("No process p9.".into())
    );
}

#[test]
fn stops_reach_what_runs_and_leave_the_rest() {
    let r = rig();
    let (control, mut told) = unbounded_channel();
    r.put(Proc {
        control: Some(control),
        ..proc(1, "c")
    });
    r.put(proc(2, "c"));
    r.put(ended(3, "c", Some(0)));
    r.procs.stop_run(1);
    r.procs.stop_run(2);
    r.procs.stop_run(3);
    r.procs.stop_run(9);
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    assert_eq!(r.with(2, |p| p.stop_by), Some(StopBy::User));
    assert_eq!(r.with(3, |p| p.stop_by), None);
    r.procs.stop_task("t");
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    r.procs.stop("p1").unwrap();
    r.procs.stop("p2").unwrap();
    r.procs.stop("p3").unwrap();
    assert_eq!(r.procs.stop("p9"), Err("No process p9.".into()));
    assert_eq!(r.with(3, |p| p.stop_by), None);

    // A message moves only a foreground command of that task.
    r.put(Proc {
        background: false,
        ..proc(4, "c")
    });
    r.put(Proc {
        background: false,
        task: "other".into(),
        ..proc(5, "c")
    });
    r.procs.to_background_task("t");
    assert!(r.with(4, |p| p.to_background));
    assert!(!r.with(5, |p| p.to_background));
    assert!(!r.with(1, |p| p.to_background));
    r.procs.to_background("p5").unwrap();
    assert!(r.with(5, |p| p.to_background));
    assert_eq!(
        r.procs.to_background("p3"),
        Err("No running process p3.".into())
    );
    assert_eq!(
        r.procs.more_time("p1", 5),
        Err("p1 runs in the background; it has no wait.".into())
    );
    assert_eq!(
        r.procs.more_time("p3", 5),
        Err("No running process p3.".into())
    );
}

#[test]
fn an_id_of_an_earlier_run_is_said_to_be_gone_with_the_restart() {
    let r = rig();
    r.procs.lock().earlier.push(OpenRun {
        task: "t".into(),
        step: 1,
        line: "tool".into(),
        cwd: "there".into(),
        pid: None,
        log: None,
        state: "left running; Galamay can no longer stop it".into(),
        started_at: 0,
    });
    let why = r.procs.ai_stop("p1", "c", None).unwrap_err();
    assert!(why.contains("Galamay restarted"), "{why}");
    let listed = r.procs.ai_list("c", None);
    assert!(
        listed.starts_with("No processes in this chat.\n"),
        "{listed}"
    );
    assert!(listed.contains("1 commands of earlier runs"), "{listed}");
    let all = r.procs.list();
    assert!(all[0].earlier && all[0].detached, "{all:?}");
}

#[test]
fn a_list_shows_eight_ended_commands_and_news_names_eight() {
    let r = rig();
    for n in 1..=10 {
        r.put(ended(n, "c", Some(0)));
    }
    let listed = r.procs.ai_list("c", None);
    assert!(listed.contains("process: p10\n"), "{listed}");
    assert!(listed.contains("process: p3\n"), "{listed}");
    assert!(!listed.contains("process: p2\n"), "{listed}");
    assert!(!r.with(2, |p| p.end_shown));
    assert!(r.with(3, |p| p.end_shown));
    let news = r.procs.news("c").unwrap();
    assert!(news.contains("and 2 more: proc.list shows them"), "{news}");
}

#[test]
fn only_ends_nobody_asked_for_and_nobody_heard_of_are_told() {
    let r = rig();
    r.put(ended(1, "c", None));
    r.put(Proc {
        stop_by: Some(StopBy::Limit),
        ..ended(2, "c", None)
    });
    r.put(Proc {
        stop_by: Some(StopBy::User),
        ..ended(3, "c", None)
    });
    r.put(Proc {
        could_not_start: Some("x".into()),
        ..ended(4, "c", None)
    });
    r.put(Proc {
        end_shown: true,
        ..ended(5, "c", Some(1))
    });
    r.put(Proc {
        background: false,
        ..ended(6, "c", Some(1))
    });
    r.put(proc(7, "c"));
    let told: Vec<(u64, String)> = r
        .procs
        .ended_by_themselves()
        .into_iter()
        .map(|e| (e.n, e.how))
        .collect();
    assert_eq!(
        told,
        [
            (1, "ended without an exit code".to_string()),
            (2, "ended without an exit code".to_string())
        ]
    );
    r.procs.end_told(1);
    r.procs.end_told(99);
    assert!(!r.procs.end_untold(1));
    assert!(r.procs.end_untold(2));
}

#[test]
fn typing_into_a_closed_or_deaf_input_is_said() {
    let r = rig();
    let go = AtomicBool::new(false);
    let type_it = |n: u64| r.procs.type_text(n, "y", true, false, Some(0), None, &go);
    let input = |id: &str| {
        r.procs
            .input_request(id, "c", Request::new("w", "proc.write", json!({})))
    };
    assert!(type_it(9).unwrap_err().contains("ended before"));
    r.put(Proc {
        input: true,
        ..proc(1, "c")
    });
    assert_eq!(input("p1").unwrap_err(), "The input of p1 is closed.");
    assert_eq!(type_it(1), Err("The input of p1 is closed.".into()));
    // The writer is gone.
    let (to, from) = unbounded_channel::<Typed>();
    drop(from);
    r.with(1, |p| p.stdin = Some(to));
    assert_eq!(type_it(1), Err("The input of p1 is closed.".into()));
    assert!(r.with(1, |p| p.stdin.is_none()));
    // The program closed it: the write fails.
    let (to, mut from) = unbounded_channel::<Typed>();
    r.with(1, |p| p.stdin = Some(to));
    std::thread::scope(|s| {
        s.spawn(|| {
            let t = from.blocking_recv().unwrap();
            assert_eq!(t.bytes, b"y\n");
            let _ = t
                .taken
                .send(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)));
        });
        let why = type_it(1).unwrap_err();
        assert!(why.starts_with("The program closed its input ("), "{why}");
    });
    assert!(r.with(1, |p| p.stdin.is_none()));
    // Nobody reads: said after a while, and the input stays.
    let (to, _from) = unbounded_channel::<Typed>();
    r.with(1, |p| p.stdin = Some(to));
    let why = type_it(1).unwrap_err();
    assert!(why.contains("has not read the text in 5 seconds"), "{why}");
    assert!(r.with(1, |p| p.stdin.is_some()));
}

#[test]
fn what_is_typed_is_answered_by_a_line_or_the_wait_ends() {
    let r = rig();
    let (to, mut from) = unbounded_channel::<Typed>();
    r.put(Proc {
        input: true,
        stdin: Some(to),
        ..proc(1, "c")
    });
    std::thread::scope(|s| {
        s.spawn(|| {
            while let Some(t) = from.blocking_recv() {
                let _ = t.taken.send(Ok(()));
                if t.end {
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
                r.lines(1, &["yes, done"]);
            }
        });
        let go = AtomicBool::new(false);
        let began = Instant::now();
        // Output that came and stopped answers it.
        r.procs
            .type_text(1, "a", false, false, Some(30), None, &go)
            .unwrap();
        r.procs
            .type_text(1, "b", true, false, Some(30), Some("done"), &go)
            .unwrap();
        assert!(began.elapsed() < Duration::from_secs(20));
        assert_eq!(r.with(1, |p| p.unended.clone()), "");
        // The end of the input: it is closed afterwards.
        r.procs
            .type_text(1, "c", false, true, Some(0), None, &go)
            .unwrap();
    });
    assert!(r.with(1, |p| p.stdin.is_none()));
}

#[test]
fn a_port_of_this_chat_is_named_and_stopped_and_one_of_another_is_left() {
    let r = rig();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (control, mut told) = unbounded_channel();
    // This test's own process stands for the program the chat started.
    r.put(Proc {
        pid: Some(std::process::id()),
        control: Some(control),
        ..proc(1, "c")
    });
    let mine = r.procs.ai_ports("c", None, None).unwrap();
    assert!(
        mine.contains(&format!("port {port} on 127.0.0.1")),
        "{mine}"
    );
    assert!(mine.contains("which is p1"), "{mine}");
    let listed = r.procs.list();
    assert!(listed[0].ports.iter().any(|x| x.port == port), "{listed:?}");
    let other = r.procs.ai_ports("d", Some(port), None).unwrap_err();
    assert!(other.contains("belongs to another chat (p1)"), "{other}");
    assert!(told.try_recv().is_err());
    let text = r.procs.ai_ports("c", Some(port), None).unwrap();
    assert!(
        text.contains(&format!("Port {port} was held by ")),
        "{text}"
    );
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    let row = PortRow {
        port: 1,
        address: "::1".into(),
        pid: 2,
        name: "a\nb".into(),
        owner: None,
        child: false,
    };
    // A name with a line break cannot forge a line of the result.
    assert!(!row.describe(true).contains('\n'), "{}", row.describe(true));
    assert!(!row.describe(false).contains('\n'));
}

#[test]
fn reading_waits_for_new_lines_or_the_text_asked_for() {
    let r = rig();
    r.put(proc(1, "c"));
    let go = AtomicBool::new(false);
    let read = |wait: u64, until: Option<&str>, stop: &AtomicBool| {
        r.procs
            .ai_read("p1", "c", &ReadForm::New, wait, until, stop, None)
            .unwrap()
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            r.lines(1, &["first"]);
            std::thread::sleep(Duration::from_millis(300));
            r.lines(1, &["second"]);
        });
        let (body, any) = read(20, Some("second"), &go);
        assert!(any && body.contains("| second"), "{body}");
    });
    r.lines(1, &["third"]);
    let began = Instant::now();
    assert!(read(20, None, &go).1);
    // Nothing new: a set stop, and the end of the wait, both end it.
    assert!(!read(20, None, &AtomicBool::new(true)).1);
    assert!(!read(1, None, &go).1);
    r.with(1, |p| p.ended = Some(Instant::now()));
    assert!(!read(20, None, &go).1);
    assert!(began.elapsed() < Duration::from_secs(15));
}

fn search(text: &str, line: u64) -> ReadForm {
    ReadForm::Search {
        text: text.into(),
        ignore_case: false,
        line,
    }
}

fn read(r: &Rig, form: &ReadForm) -> String {
    let go = AtomicBool::new(false);
    r.procs
        .ai_read("p1", "c", form, 0, None, &go, None)
        .unwrap()
        .0
}

#[test]
fn what_is_no_longer_in_memory_or_the_log_is_said_to_be_missing() {
    let r = rig();
    r.put(proc(1, "c"));
    let long = "x".repeat(2000);
    let lines: Vec<&str> = std::iter::repeat_n(long.as_str(), 300).collect();
    r.lines(1, &lines);
    // No log: the middle is gone.
    let body = read(&r, &ReadForm::Range { line: 20, lines: 5 });
    assert!(body.contains("These lines are not kept"), "{body}");
    let body = read(&r, &search("nothing", 20));
    assert!(body.contains("Older lines are not kept"), "{body}");
    // A range that starts in the lost middle and reaches the end shows the
    // end, within the size of one result.
    let body = read(
        &r,
        &ReadForm::Range {
            line: 20,
            lines: 200,
        },
    );
    assert!(body.contains("These lines are not kept"), "{body}");
    let page = r.procs.output("p1", 20, 5).unwrap();
    assert_eq!(page.gap.as_deref(), Some("Older lines are not kept."));
    assert!(page.lines.is_empty());
    assert_eq!((page.from, page.to), (20, 20));
    // More new lines than one read holds.
    let body = read(&r, &ReadForm::New);
    assert!(
        body.contains("more new lines: call proc.read again"),
        "{body}"
    );
    // A search stops at the size of one result and says where to go on.
    let body = read(&r, &search("x", 1));
    assert!(body.contains("more may follow"), "{body}");
}

#[test]
fn lines_removed_from_a_long_log_are_said() {
    let r = rig();
    r.put(proc(1, "c"));
    r.log(1, "t-p1");
    for n in 0..8u64 {
        r.with(1, |p| {
            if n > 0 {
                p.log.as_mut().unwrap().seg_bytes = SEGMENT_BYTES;
            }
        });
        let long = "x".repeat(HEAD_CHARS);
        r.lines(1, &[&long]);
    }
    let text = "x".repeat(2000);
    let lines: Vec<&str> = std::iter::repeat_n(text.as_str(), 300).collect();
    r.lines(1, &lines);
    let removed = r.with(1, |p| p.log.as_ref().unwrap().removed_upto);
    assert!(removed >= 4, "{removed}");
    let gap = format!("Lines 1 to {removed} were removed from the log to save space.");
    let body = read(&r, &ReadForm::Range { line: 2, lines: 8 });
    assert!(body.contains(&gap), "{body}");
    let page = r.procs.output("p1", 2, 8).unwrap();
    assert_eq!(page.gap.as_deref(), Some(gap.as_str()));
    assert_eq!(page.from, removed + 1);
}

#[test]
fn a_search_of_a_huge_log_stops_and_says_where_to_go_on() {
    let r = rig();
    r.put(proc(1, "c"));
    r.log(1, "big-p1");
    let text = "q".repeat(1 << 20);
    r.with(1, |p| {
        for n in 1..=70 {
            p.log.as_mut().unwrap().write(&Entry {
                n,
                err: false,
                tenths: 0,
                text: text.clone(),
                cont: false,
            });
        }
        p.out.lines = 70;
    });
    // The parts of the log are 32 MB each; one search reads 64 MB.
    let body = read(&r, &search("absent", 1));
    assert!(body.contains("more may follow"), "{body}");
}

#[test]
fn a_long_state_is_cut_for_the_side_panel() {
    let r = rig();
    r.put(Proc {
        could_not_start: Some("w".repeat(2000)),
        ..ended(1, "c", None)
    });
    let e = r.procs.entries("c").remove(0);
    assert_eq!(
        e.state.chars().count(),
        galamay_protocol::wire::MAX_PROCESS_STATE_CHARS
    );
    assert!(e.state.ends_with('…'));
}

fn old_file(path: &Path, len: u64) {
    let f = File::create(path).unwrap();
    f.set_len(len).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}

#[test]
fn the_logs_are_held_to_their_number_and_their_size_and_running_ones_stay() {
    let r = rig();
    let dir = r.dir();
    std::fs::create_dir_all(&dir).unwrap();
    for n in 0..LOGS_MAX_FILES {
        old_file(&dir.join(format!("a{n:04}.log")), 1);
    }
    let out = dir.join(format!("{}-p1.out", r.procs.inner.run_tag));
    old_file(&out, 1);
    r.put(Proc {
        detached: true,
        ..proc(1, "c")
    });
    r.procs.sweep_logs();
    assert!(out.exists(), "the output of a running process stays");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), LOGS_MAX_FILES);
    assert!(!dir.join("a0000.log").exists(), "the oldest goes first");
    assert_eq!(r.procs.clear_logs(), LOGS_MAX_FILES - 1);
    assert!(out.exists());

    old_file(&dir.join("big.log"), LOGS_MAX_BYTES + 1);
    old_file(&dir.join("small.log"), 1);
    r.procs.sweep_logs();
    assert!(!dir.join("big.log").exists());

    std::fs::remove_dir_all(&dir).unwrap();
    r.procs.sweep_logs();
    assert_eq!(r.procs.clear_logs(), 0);
}

#[test]
fn quitting_writes_the_end_of_a_log_and_tells_what_it_stops() {
    let r = rig();
    let (control, mut told) = unbounded_channel();
    r.put(Proc {
        detached: true,
        ..proc(1, "c")
    });
    r.log(1, "left-p1");
    r.put(proc(2, "c"));
    r.put(Proc {
        control: Some(control),
        ..proc(3, "c")
    });
    let began = Instant::now();
    r.procs.shutdown();
    // Neither of the two that were to stop did: the quit waits 5 seconds.
    assert!(began.elapsed() >= Duration::from_secs(5));
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    assert_eq!(r.with(2, |p| p.stop_by), Some(StopBy::Galamay));
    assert_eq!(r.with(1, |p| p.stop_by), None);
    let log = std::fs::read_to_string(r.data.path().join("left-p1.log")).unwrap();
    assert!(
        log.contains("# ended: left running when Galamay quit"),
        "{log}"
    );
}

/// A program that is there; the node only plans it, and nothing starts it.
fn a_program() -> PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(root) if cfg!(windows) => PathBuf::from(root).join("System32").join("cmd.exe"),
        _ => PathBuf::from("/bin/sh"),
    }
}

/// A node with commands on for a folder, and a task in it with a step.
fn with_task(r: &Rig, folder: &Path) -> u32 {
    let path = folder.to_string_lossy().into_owned();
    r.node
        .add_scope(&path, galamay_node::Access::ReadWrite)
        .unwrap();
    r.node.set_commands(&path, true).unwrap();
    let program = a_program();
    let (outcome, start) = r
        .node
        .execute_run_by_user(
            "t",
            &Request::new(
                "r",
                "proc.run",
                json!({"program": program, "args": [], "cwd": path, "background": true}),
            ),
        )
        .unwrap();
    start.unwrap_or_else(|| panic!("{}", outcome.body)).step
}

#[test]
fn a_run_left_open_by_an_earlier_galamay_is_closed_when_it_was_stopped_with_it() {
    let r = rig();
    let folder = tempfile::tempdir().unwrap();
    let step = with_task(&r, folder.path());
    r.node.run_started("t", step, 4, None, false).unwrap();
    let Rig {
        data, node, procs, ..
    } = r;
    drop(procs);
    drop(node);
    let again = rig_on(data);
    let all = again.procs.list();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].state, "ended when Galamay stopped");
    // It is recorded as ended, so the next start does not list it again.
    let Rig {
        data, node, procs, ..
    } = again;
    drop(procs);
    drop(node);
    assert!(rig_on(data).procs.list().is_empty());
}

#[test]
fn the_users_restart_is_refused_when_the_process_will_not_stop() {
    let r = rig();
    let folder = tempfile::tempdir().unwrap();
    with_task(&r, folder.path());
    let (control, _told) = unbounded_channel();
    let program = a_program();
    r.put(Proc {
        control: Some(control),
        program,
        args: Vec::new(),
        cwd: folder.path().to_path_buf(),
        limit_secs: Some(1),
        input: true,
        ..proc(1, "c")
    });
    // What a restart asks for is what was run, with the limit in its range.
    let again = r.procs.restart_request("p1", Some("c"), "x").unwrap();
    assert_eq!(again.args["limit_secs"], json!(RESTART_LIMIT_MIN));
    assert_eq!(again.args["input"], json!(true));
    assert_eq!(
        r.procs.restart_by_user("p1"),
        Err("p1 did not stop in 5 seconds, so it was not started again.".into())
    );
    assert_eq!(r.procs.lock().procs.len(), 1);
    // A task the node cannot write for: said, and nothing is stopped.
    r.with(1, |p| p.task = "x".repeat(300));
    assert!(r.procs.restart_by_user("p1").is_err());
    // A folder that is gone is refused by the node, in its words.
    r.with(1, |p| {
        p.task = "t".into();
        p.cwd = folder.path().join("gone");
    });
    let why = r.procs.restart_by_user("p1").unwrap_err();
    assert!(why.contains("gone"), "{why}");
}

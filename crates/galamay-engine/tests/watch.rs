//! fs.watch, fs.watch.read and fs.watch.stop (section 6, "Watching"):
//! watches kept per chat, capped, ended by lack of reads or by the task,
//! and never looking outside the granted folders.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use galamay_engine::{Access, WATCH_IDLE_STOP, WATCHES_PER_CHAT};
use serde_json::{Value, json};

/// Calls `fs.watch.read` until `want` shows up in its text, for up to 20
/// seconds of real time (a watch looks every 2 seconds).
async fn read_until(c: &mut Client, tab: i64, turn: &mut u64, id: &str, want: &str) -> String {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let st = c
            .step(
                tab,
                *turn,
                json!([{"id": "r", "tool": "fs.watch.read", "args": {"id": id}}]),
            )
            .await;
        *turn += 1;
        let text = st["text"].as_str().unwrap().to_owned();
        if text.contains(want) {
            return text;
        }
        assert!(Instant::now() < until, "never saw {want}: {text}");
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
}

fn watch_id(text: &str, call: &str) -> String {
    let r = result_of(text, call);
    let at = r.find(" as w").expect(&r) + 4;
    r[at..].split(':').next().unwrap().to_owned()
}

async fn start(c: &mut Client, env: &Env, tab: i64, turn: u64, rel: &str, rec: bool) -> Value {
    c.step(
        tab,
        turn,
        json!([{"id": "w", "tool": "fs.watch", "args": {"path": env.at(rel), "recursive": rec}}]),
    )
    .await
}

#[tokio::test]
async fn a_watch_reports_created_changed_and_deleted_files_and_lists_in_the_app() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("keep.txt", "one");
    env.put("gone.txt", "bye");
    env.put("node_modules/x/ignored.js", "x");
    env.put(".git/HEAD", "x");
    let mut c = env.ready(1).await;
    let st = start(&mut c, &env, 1, 1, "", true).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "ok", "{text}");
    let id = watch_id(text, "w");
    let listed = env.engine().watches().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert!(listed[0].recursive);
    env.put("keep.txt", "two, longer");
    env.put("new.txt", "n");
    env.put("node_modules/x/other.js", "y");
    env.put(".git/index", "y");
    std::fs::remove_file(env.path("gone.txt")).unwrap();
    let mut turn = 2;
    let text = read_until(&mut c, 1, &mut turn, &id, "deleted gone.txt").await;
    assert!(text.contains("created new.txt"), "{text}");
    assert!(text.contains("modified keep.txt"), "{text}");
    assert!(
        !text.contains("node_modules") && !text.contains(".git"),
        "{text}"
    );
    // Read again: nothing new.
    let st = c
        .step(
            1,
            turn,
            json!([{"id": "r", "tool": "fs.watch.read", "args": {"id": id}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(result_of(text, "r").contains("No changes"), "{text}");
    // Stop it.
    let st = c
        .step(
            1,
            turn + 1,
            json!([{"id": "s", "tool": "fs.watch.stop", "args": {"id": id}}]),
        )
        .await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "s"), "ok");
    assert!(env.engine().watches().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn watching_outside_the_grants_or_through_a_link_is_refused() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("o.txt"), "x").unwrap();
    let mut c = env.ready(1).await;
    let away = outside.path().to_string_lossy().replace('\\', "/");
    let st = c
        .step(
            1,
            1,
            json!([
                {"id": "a", "tool": "fs.watch", "args": {"path": away}},
                {"id": "b", "tool": "fs.watch", "args": {"path": env.at("../x")}},
                {"id": "c", "tool": "fs.watch", "args": {"path": env.at("missing")}},
                {"id": "d", "tool": "fs.watch", "args": {"path": env.at(""), "extra": 1}}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    for id in ["a", "b", "c", "d"] {
        assert_ne!(status_of(text, id), "ok", "{id}: {text}");
    }
    assert!(env.engine().watches().await.unwrap().is_empty());
    // A link inside the granted folder to a folder outside is not followed.
    let link = env.path("lnk");
    if make_dir_link(&link, outside.path()) {
        let st = start(&mut c, &env, 1, 2, "lnk", true).await;
        let text = st["text"].as_str().unwrap();
        assert_ne!(status_of(text, "w"), "ok", "{text}");
        // Watching the folder that holds the link lists the link and never
        // goes through it.
        let st = start(&mut c, &env, 1, 3, "", true).await;
        let text = st["text"].as_str().unwrap();
        let id = watch_id(text, "w");
        std::fs::write(outside.path().join("later.txt"), "x").unwrap();
        tokio::time::sleep(Duration::from_millis(4500)).await;
        let st = c
            .step(
                1,
                4,
                json!([{"id": "r", "tool": "fs.watch.read", "args": {"id": id}}]),
            )
            .await;
        let text = st["text"].as_str().unwrap();
        assert!(
            !text.contains("later.txt") && !text.contains("o.txt"),
            "{text}"
        );
    }
    env.stop().await;
}

fn make_dir_link(link: &std::path::Path, target: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|o| o.status.success())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

#[tokio::test]
async fn a_chat_has_a_few_watches_and_cannot_use_another_chats() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.chat_ready(2).await;
    let mut ids = Vec::new();
    for n in 0..WATCHES_PER_CHAT {
        env.put(&format!("d{n}/f.txt"), "x");
        let st = start(&mut c, &env, 1, 1 + n as u64, &format!("d{n}"), false).await;
        ids.push(watch_id(st["text"].as_str().unwrap(), "w"));
    }
    let st = start(&mut c, &env, 1, 20, "", false).await;
    let text = st["text"].as_str().unwrap();
    assert_ne!(status_of(text, "w"), "ok", "{text}");
    assert!(result_of(text, "w").contains("most it may have"), "{text}");
    // Another chat cannot read or stop them.
    let st = c
        .step(
            2,
            1,
            json!([
                {"id": "r", "tool": "fs.watch.read", "args": {"id": ids[0]}},
                {"id": "s", "tool": "fs.watch.stop", "args": {"id": ids[0]}},
                {"id": "x", "tool": "fs.watch.read", "args": {"id": "../etc"}}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    for id in ["r", "s", "x"] {
        assert_ne!(status_of(text, id), "ok", "{id}: {text}");
    }
    assert_eq!(
        env.engine().watches().await.unwrap().len(),
        WATCHES_PER_CHAT
    );
    // The user can stop one from the app.
    env.engine().stop_watch(&ids[0]).await.unwrap();
    assert_eq!(
        env.engine().watches().await.unwrap().len(),
        WATCHES_PER_CHAT - 1
    );
    assert!(env.engine().stop_watch("w999").await.is_err());
    env.stop().await;
}

#[tokio::test]
async fn a_watch_ends_without_reads_when_the_task_ends_and_when_the_grant_goes() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("a/f.txt", "x");
    env.put("b/f.txt", "x");
    env.put("c/f.txt", "x");
    let mut c = env.ready(1).await;
    let st = start(&mut c, &env, 1, 1, "a", false).await;
    let a = watch_id(st["text"].as_str().unwrap(), "w");
    start(&mut c, &env, 1, 2, "b", false).await;
    assert_eq!(env.engine().watches().await.unwrap().len(), 2);
    // No read for the idle time: it ends on its next look. The time passes in
    // steps in which the extension is heard from, as in life: the engine has
    // its word that the last results arrived, and does not drop a silent link.
    c.sync().await;
    let step = Duration::from_secs(45);
    let mut passed = Duration::ZERO;
    while passed < WATCH_IDLE_STOP + Duration::from_secs(5) {
        env.advance(step).await;
        c.sync().await;
        passed += step;
    }
    let until = Instant::now() + Duration::from_secs(15);
    while !env.engine().watches().await.unwrap().is_empty() {
        assert!(Instant::now() < until, "idle watches did not end");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let st = c
        .step(
            1,
            3,
            json!([{"id": "r", "tool": "fs.watch.read", "args": {"id": a}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(
        result_of(text, "r").contains("ended") || result_of(text, "r").contains("no watch"),
        "{text}"
    );
    // The task's end stops its watches.
    let st = start(&mut c, &env, 1, 4, "c", false).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "w"), "ok");
    assert_eq!(env.engine().watches().await.unwrap().len(), 1);
    let task = env.engine().live_tasks().await.unwrap()[0].task.clone();
    env.engine().stop_task(&task).await.unwrap();
    assert!(env.engine().watches().await.unwrap().is_empty());
    // Taking the grant away ends a watch on its next look.
    c.chat_ready(2).await;
    let st = start(&mut c, &env, 2, 1, "a", false).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "w"), "ok");
    env.engine().remove_scope(&env.dir()).await.unwrap();
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let all = env.engine().watches().await.unwrap();
        if all.is_empty() {
            break;
        }
        assert!(Instant::now() < until, "the watch outlived its grant");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    env.stop().await;
}

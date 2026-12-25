//! What Galamay sends by itself (section 12): scheduled messages, and word
//! of processes that ended while the user was away. The time of day is the
//! test's; a long wait moves only that, as a computer's sleep may, so the
//! extension's session stays open.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, Clock as _, EngineEvent, RunResult, SavedPrompt, ScheduleDraft,
    ScheduleInfo, TaskState, UNATTENDED_FILE, When,
};
use jiff::tz::TimeZone;
use serde_json::{Value, json};

const SCHEDULED: &str = "Galamay sent this message at a time the user set. The user may be away.";
const RUN_NOW: &str = "Galamay sent this scheduled message now because the user asked for it.";
const ENDED: &str =
    "Galamay sent this by itself because a background process ended. The user may be away.";

/// A local date and time of `zone` in milliseconds. 2027-01-04 is a Monday.
fn at(zone: &str, s: &str) -> i64 {
    let dt: jiff::civil::DateTime = s.parse().unwrap();
    dt.to_zoned(TimeZone::get(zone).unwrap())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn utc(s: &str) -> i64 {
    at("UTC", s)
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

/// Waits until the engine has had a whole tick from now, and so has seen what
/// happened before.
async fn ticked(env: &Env) {
    let from = env.engine().automatic_ticks().await.unwrap();
    while env.engine().automatic_ticks().await.unwrap() == from {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn set(env: &Env, ms: i64) {
    env.clock.set_wall_ms(ms);
    ticked(env).await;
    settle().await;
}

async fn later(env: &Env, secs: i64) {
    set(env, env.clock.wall_ms() + secs * 1000).await;
}

fn daily(time: &str) -> When {
    When::Days {
        days: (1..=7).collect(),
        time: time.into(),
    }
}

fn draft(name: &str, tab: i64, when: When) -> ScheduleDraft {
    ScheduleDraft {
        id: None,
        name: name.into(),
        text: Some("Run the tests.".into()),
        prompt: None,
        site: "chatgpt".into(),
        chat: format!("chat{tab}"),
        when,
    }
}

async fn one(env: &Env, id: &str) -> ScheduleInfo {
    env.engine()
        .unattended()
        .await
        .unwrap()
        .schedules
        .into_iter()
        .find(|s| s.id == id)
        .unwrap()
}

fn delivery(say: &Value, error: Option<&str>) -> Value {
    let mut d = json!({"type": "delivery", "re": say["id"], "ok": error.is_none()});
    if let Some(e) = error {
        d["error"] = json!(e);
    }
    d
}

/// The page of tab 1 says it is in this state, and the engine has heard.
async fn state(c: &mut Client, state: &str) {
    c.tab_state(1, state).await;
    c.sync().await;
}

async fn hidden(c: &mut Client, hidden: bool) {
    c.send(json!({"type": "chat_page", "tab": 1, "chat": "chat1", "hidden": hidden}))
        .await;
    c.sync().await;
}

/// Waits until the engine has had what the page sent before, and a whole
/// tick after it.
async fn heard(env: &Env, c: &mut Client) {
    c.sync().await;
    ticked(env).await;
}

/// The page's answer to `say`, heard by the engine.
async fn delivered(env: &Env, c: &mut Client, say: &Value, error: Option<&str>) {
    c.send(delivery(say, error)).await;
    heard(env, c).await;
}

/// The next `say`, delivered.
async fn take(env: &Env, c: &mut Client) -> Value {
    let say = c.expect_type("say").await;
    delivered(env, c, &say, None).await;
    settle().await;
    say
}

async fn nothing_sent(c: &mut Client) {
    c.none_of("say").await;
}

/// Waits until schedule `id` says why it waits: the engine's next tick may be
/// late on a busy computer, and the clock must not move on before it.
async fn waits(env: &Env, id: &str, why: &str) {
    let mut got = None;
    for _ in 0..200 {
        got = one(env, id).await.waiting;
        if got.as_deref().is_some_and(|w| w.contains(why)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not waiting with {why:?}: {got:?}");
}

/// "Run now", with the page's answer. Without a `say` to answer, the
/// refusal.
async fn run_now(env: &Env, c: &mut Client, id: &str) -> Result<(), String> {
    let engine = env.engine();
    let call = engine.run_schedule_now(id);
    tokio::pin!(call);
    loop {
        tokio::select! {
            r = &mut call => return r.map_err(|e| e.to_string()),
            say = c.expect_type("say") => {
                delivered(env, c, &say, None).await;
            }
        }
    }
}

/// An engine whose clock says Monday 08:00 (UTC), with chat 1 open.
async fn monday() -> (Env, Client) {
    let mut env = Env::new().await;
    env.clock.set_wall_ms(utc("2027-01-04T08:00:00"));
    let c = env.ready(1).await;
    (env, c)
}

#[tokio::test]
async fn a_schedule_sends_at_its_time_with_a_line_before_the_users_text() {
    let (mut env, mut c) = monday().await;
    assert!(!env.engine().unattended().await.unwrap().told);
    let mut d = draft("morning", 1, daily("09:00"));
    d.text = Some("Run the tests.\r\nThen say what failed.".into());
    let id = env.engine().save_schedule(d).await.unwrap();
    env.event(|e| matches!(e, EngineEvent::UnattendedChanged {}))
        .await;
    assert!(env.engine().unattended().await.unwrap().told);
    let s = one(&env, &id).await;
    assert_eq!(s.next, Some(utc("2027-01-04T09:00:00")));
    assert!(s.chat_open && s.last.is_none() && s.waiting.is_none());

    set(&env, utc("2027-01-04T08:59:59")).await;
    nothing_sent(&mut c).await;
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = take(&env, &mut c).await;
    assert_eq!(say["tab"], 1);
    assert_eq!(say["chat"], "chat1");
    assert_eq!(
        say["text"],
        format!("{SCHEDULED}\nRun the tests.\nThen say what failed.")
    );
    let s = one(&env, &id).await;
    assert_eq!(s.last.unwrap().result, RunResult::Sent);
    assert_eq!(s.next, Some(utc("2027-01-05T09:00:00")));
    later(&env, 300).await;
    nothing_sent(&mut c).await;

    // A journal row as a control client's send has, without the text.
    let rows = serde_json::to_string(&env.engine().journal("control").await.unwrap()).unwrap();
    assert!(rows.contains("schedule.say") && rows.contains("Sent by a schedule"));
    assert!(!rows.contains("Run the tests"), "{rows}");

    // A one-time message has one time and stays in the list.
    let once = env
        .engine()
        .save_schedule(draft(
            "once",
            1,
            When::Once {
                at: "2027-01-04T10:00".into(),
            },
        ))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T10:00:00")).await;
    take(&env, &mut c).await;
    let s = one(&env, &once).await;
    assert_eq!(s.next, None);
    set(&env, utc("2027-01-06T10:00:00")).await;
    env.engine().remove_schedule(&once).await.unwrap();
    env.engine().remove_schedule(&once).await.unwrap_err();
    env.stop().await;
}

#[tokio::test]
async fn it_waits_until_the_chat_can_take_it() {
    let (mut env, mut c) = monday().await;
    env.grant(Access::ReadWrite).await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    let day = |d: u32| utc(&format!("2027-01-{d:02}T09:00:00"));

    // The AI is writing.
    state(&mut c, "busy").await;
    set(&env, day(4)).await;
    nothing_sent(&mut c).await;
    waits(&env, &id, "still writing").await;
    later(&env, 14 * 60).await;
    state(&mut c, "ready").await;
    take(&env, &mut c).await;
    assert_eq!(one(&env, &id).await.waiting, None);

    // The page needs the user.
    state(&mut c, "needs_user").await;
    set(&env, day(5)).await;
    waits(&env, &id, "not ready").await;
    state(&mut c, "ready").await;
    take(&env, &mut c).await;

    // The tab shows another chat: none is opened for it.
    c.new_chat(1, "another").await;
    c.sync().await;
    set(&env, day(6)).await;
    nothing_sent(&mut c).await;
    waits(&env, &id, "not open").await;
    c.new_chat(1, "chat1").await;
    take(&env, &mut c).await;

    // No extension.
    c.close().await;
    set(&env, day(7)).await;
    waits(&env, &id, "not connected").await;
    let mut c = env.ready(1).await;
    take(&env, &mut c).await;

    // Calls wait for approval. Once answered, and the results are in, the
    // task waits for the AI's next reply, and the message may go.
    c.calls(
        1,
        1,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}}]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    set(&env, day(8)).await;
    nothing_sent(&mut c).await;
    waits(&env, &id, "approval").await;
    c.decide(&task, &["w"], false, "once").await;
    let results = c.send_text(1).await;
    later(&env, 1).await;
    nothing_sent(&mut c).await;
    waits(&env, &id, "working").await;
    c.deliver(&results).await;
    take(&env, &mut c).await;

    // A paused task stays paused.
    c.calls(
        1,
        2,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let results = c.send_text(1).await;
    c.fail_delivery(&results, "page_left_during_send").await;
    heard(&env, &mut c).await;
    set(&env, day(9)).await;
    nothing_sent(&mut c).await;
    waits(&env, &id, "paused").await;
    env.engine().stop_task(&task).await.unwrap();
    take(&env, &mut c).await;
    env.stop().await;
}

#[tokio::test]
async fn a_background_tab_is_used_and_a_tab_in_front_is_taken_first() {
    let (env, mut c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();

    hidden(&mut c, true).await;
    set(&env, utc("2027-01-04T09:00:00")).await;
    assert_eq!(take(&env, &mut c).await["tab"], 1);

    // The page took it but draws nothing until it is shown: sent.
    set(&env, utc("2027-01-05T09:00:00")).await;
    let say = c.expect_type("say").await;
    delivered(&env, &mut c, &say, Some("taken_tab_hidden")).await;
    settle().await;
    let s = one(&env, &id).await;
    assert_eq!(s.failures, 0);
    let last = s.last.unwrap();
    assert_eq!(last.result, RunResult::Sent);
    assert!(last.why.unwrap().contains("background"));

    // Typed and not seen sent: failed, and not typed again.
    set(&env, utc("2027-01-06T09:00:00")).await;
    let say = c.expect_type("say").await;
    delivered(&env, &mut c, &say, Some("not_sent")).await;
    later(&env, 120).await;
    nothing_sent(&mut c).await;
    let s = one(&env, &id).await;
    assert_eq!(s.failures, 1);
    assert_eq!(s.last.unwrap().result, RunResult::Failed);

    // Two tabs show the chat: the one in front.
    c.new_chat(2, "chat1").await;
    c.sync().await;
    set(&env, utc("2027-01-07T09:00:00")).await;
    assert_eq!(take(&env, &mut c).await["tab"], 2);
    env.stop().await;
}

#[tokio::test]
async fn missed_after_15_minutes_and_paused_after_three() {
    let (mut env, mut c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    state(&mut c, "busy").await;
    for d in 4..=6u32 {
        set(&env, utc(&format!("2027-01-{d:02}T09:00:00"))).await;
        waits(&env, &id, "still writing").await;
        later(&env, 15 * 60 + 1).await;
        let e = env
            .event(|e| matches!(e, EngineEvent::UnattendedNotice { .. }))
            .await;
        let EngineEvent::UnattendedNotice { what } = e else {
            unreachable!()
        };
        assert!(what.contains("was missed"), "{what}");
        assert_eq!(what.contains("paused"), d == 6, "{what}");
        let s = one(&env, &id).await;
        let last = s.last.unwrap();
        assert_eq!(last.result, RunResult::Missed);
        assert!(last.why.unwrap().contains("still writing"));
        assert_eq!(s.paused, d == 6);
    }
    state(&mut c, "ready").await;
    set(&env, utc("2027-01-07T09:00:00")).await;
    nothing_sent(&mut c).await;
    assert_eq!(one(&env, &id).await.next, None);

    // Going on starts from now: the time that passed in the pause is not sent.
    later(&env, 60).await;
    env.engine().pause_schedule(&id, false).await.unwrap();
    nothing_sent(&mut c).await;
    let s = one(&env, &id).await;
    assert_eq!((s.paused, s.failures), (false, 0));
    assert_eq!(s.next, Some(utc("2027-01-08T09:00:00")));
    env.engine().pause_schedule(&id, true).await.unwrap();
    set(&env, utc("2027-01-08T09:00:00")).await;
    nothing_sent(&mut c).await;

    // A one-time message whose time passed in a pause is not sent after it.
    let once = env
        .engine()
        .save_schedule(draft(
            "once",
            1,
            When::Once {
                at: "2027-01-08T10:00".into(),
            },
        ))
        .await
        .unwrap();
    env.engine().pause_schedule(&once, true).await.unwrap();
    set(&env, utc("2027-01-08T10:05:00")).await;
    env.engine().pause_schedule(&once, false).await.unwrap();
    nothing_sent(&mut c).await;
    assert_eq!(one(&env, &once).await.next, None);
    env.stop().await;
}

#[tokio::test]
async fn a_restart_or_a_sleep_sends_at_most_the_latest_time() {
    let (mut env, c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();

    // Galamay was closed over the time and is back within 15 minutes.
    c.close().await;
    env.engine.take().unwrap().stop().await;
    env.clock.set_wall_ms(utc("2027-01-04T09:10:00"));
    env.restart().await;
    let mut c = env.ready(1).await;
    take(&env, &mut c).await;

    // What was sent is not sent again after another restart.
    c.close().await;
    env.restart().await;
    let mut c = env.ready(1).await;
    nothing_sent(&mut c).await;

    // A sleep of days: one miss, and nothing of the days before.
    set(&env, utc("2027-01-20T12:00:00")).await;
    nothing_sent(&mut c).await;
    let s = one(&env, &id).await;
    assert_eq!(s.failures, 1);
    assert!(s.last.unwrap().why.unwrap().contains("slept"));

    // Waking within the 15 minutes sends the latest only.
    set(&env, utc("2027-01-25T09:14:00")).await;
    take(&env, &mut c).await;
    nothing_sent(&mut c).await;
    assert_eq!(one(&env, &id).await.failures, 0);

    // Every N hours, from when it was saved.
    let every = env
        .engine()
        .save_schedule(draft("hours", 1, When::Hours { hours: 3 }))
        .await
        .unwrap();
    env.engine().pause_schedule(&id, true).await.unwrap();
    assert_eq!(
        one(&env, &every).await.next,
        Some(utc("2027-01-25T12:14:00"))
    );
    set(&env, utc("2027-01-25T18:20:00")).await;
    take(&env, &mut c).await;
    nothing_sent(&mut c).await;
    assert_eq!(
        one(&env, &every).await.next,
        Some(utc("2027-01-25T21:14:00"))
    );
    // The clock set back a week: it does not wait a week.
    set(&env, utc("2027-01-18T10:00:00")).await;
    assert_eq!(
        one(&env, &every).await.next,
        Some(utc("2027-01-18T13:00:00"))
    );
    env.stop().await;
}

#[tokio::test]
async fn summer_time_skips_no_day_and_sends_no_day_twice() {
    let mut env = Env::new().await;
    assert!(env.clock.set_time_zone("Europe/Berlin"));
    env.clock
        .set_wall_ms(at("Europe/Berlin", "2027-03-27T12:00:00"));
    let mut c = env.ready(1).await;
    let id = env
        .engine()
        .save_schedule(draft("night", 1, daily("02:30")))
        .await
        .unwrap();
    // 02:30 does not exist on the 28th: 03:00 is the next minute that does.
    assert_eq!(
        one(&env, &id).await.next,
        Some(at("Europe/Berlin", "2027-03-28T03:00:00"))
    );
    set(&env, at("Europe/Berlin", "2027-03-28T01:59:00")).await;
    nothing_sent(&mut c).await;
    set(&env, at("Europe/Berlin", "2027-03-28T03:00:00")).await;
    take(&env, &mut c).await;

    // 02:30 comes twice on the 31st of October.
    let first = at("Europe/Berlin", "2027-10-31T02:30:00");
    set(&env, first).await;
    take(&env, &mut c).await;
    set(&env, first + 3600 * 1000).await;
    nothing_sent(&mut c).await;
    assert_eq!(
        one(&env, &id).await.next,
        Some(at("Europe/Berlin", "2027-11-01T02:30:00"))
    );
    env.stop().await;
}

#[tokio::test]
async fn nothing_is_sent_in_bypass() {
    let (env, mut c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let refused = run_now(&env, &mut c, &id).await.unwrap_err();
    assert!(refused.contains("Bypass"), "{refused}");
    set(&env, utc("2027-01-04T09:00:00")).await;
    nothing_sent(&mut c).await;
    let last = one(&env, &id).await.last.unwrap();
    assert_eq!(last.result, RunResult::Missed);
    assert!(last.why.unwrap().contains("Bypass"));
    // Leaving Bypass does not send what was due in it.
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    later(&env, 60).await;
    nothing_sent(&mut c).await;
    set(&env, utc("2027-01-05T09:00:00")).await;
    take(&env, &mut c).await;
    env.stop().await;
}

#[tokio::test]
async fn one_a_minute_24_a_day_in_a_chat_and_60_in_all() {
    let (mut env, mut c) = monday().await;
    c.chat_ready(2).await;
    c.chat_ready(3).await;
    let mut ids = Vec::new();
    for tab in 1..=3 {
        ids.push(
            env.engine()
                .save_schedule(draft("x", tab, When::Hours { hours: 24 }))
                .await
                .unwrap(),
        );
    }
    run_now(&env, &mut c, &ids[0]).await.unwrap();
    later(&env, 50).await;
    let refused = run_now(&env, &mut c, &ids[0]).await.unwrap_err();
    assert!(refused.contains("less than a minute"), "{refused}");
    later(&env, 11).await;
    run_now(&env, &mut c, &ids[0]).await.unwrap();
    for _ in 2..24 {
        later(&env, 61).await;
        run_now(&env, &mut c, &ids[0]).await.unwrap();
    }
    later(&env, 61).await;
    let refused = run_now(&env, &mut c, &ids[0]).await.unwrap_err();
    assert!(refused.contains("24"), "{refused}");
    for _ in 0..24 {
        later(&env, 61).await;
        run_now(&env, &mut c, &ids[1]).await.unwrap();
    }
    for _ in 0..12 {
        later(&env, 61).await;
        run_now(&env, &mut c, &ids[2]).await.unwrap();
    }
    later(&env, 61).await;
    let refused = run_now(&env, &mut c, &ids[2]).await.unwrap_err();
    assert!(refused.contains("60"), "{refused}");

    // The count is kept over a restart.
    c.close().await;
    env.restart().await;
    let mut c = env.ready(3).await;
    let refused = run_now(&env, &mut c, &ids[2]).await.unwrap_err();
    assert!(refused.contains("60"), "{refused}");
    // A day later there is room again.
    later(&env, 24 * 3600).await;
    run_now(&env, &mut c, &ids[2]).await.unwrap();
    env.stop().await;
}

#[tokio::test]
async fn what_the_page_answers_decides_the_result() {
    let (env, mut c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();

    // The page found the AI writing: nothing was typed, so it is tried again.
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = c.expect_type("say").await;
    delivered(&env, &mut c, &say, Some("chat_busy")).await;
    settle().await;
    nothing_sent(&mut c).await;
    assert_eq!(one(&env, &id).await.failures, 0);
    env.advance(Duration::from_secs(31)).await;
    take(&env, &mut c).await;
    assert_eq!(one(&env, &id).await.last.unwrap().result, RunResult::Sent);

    // Another error: failed, and not tried again.
    set(&env, utc("2027-01-05T09:00:00")).await;
    let say = c.expect_type("say").await;
    delivered(&env, &mut c, &say, Some("not_inserted")).await;
    later(&env, 120).await;
    nothing_sent(&mut c).await;
    let s = one(&env, &id).await;
    assert_eq!(s.failures, 1);
    assert_eq!(s.last.unwrap().result, RunResult::Failed);

    // No answer at all: it may have been typed, so it is not sent again.
    set(&env, utc("2027-01-06T09:00:00")).await;
    c.expect_type("say").await;
    env.advance(galamay_engine::DELIVERY_TIMEOUT + Duration::from_secs(1))
        .await;
    nothing_sent(&mut c).await;
    let s = one(&env, &id).await;
    assert_eq!(s.failures, 2);
    assert!(s.last.unwrap().why.unwrap().contains("not known"));

    // In the background after the page took it: sent. A message by hand
    // does not count against the schedule, and one that goes out clears it.
    set(&env, utc("2027-01-07T09:00:00")).await;
    let say = c.expect_type("say").await;
    delivered(&env, &mut c, &say, Some("taken_tab_hidden")).await;
    settle().await;
    let s = one(&env, &id).await;
    assert_eq!(s.failures, 0);
    assert_eq!(s.last.unwrap().result, RunResult::Sent);
    later(&env, 61).await;
    run_now(&env, &mut c, &id).await.unwrap();
    state(&mut c, "busy").await;
    let refused = run_now(&env, &mut c, &id).await.unwrap_err();
    assert!(refused.contains("still writing"), "{refused}");
    assert_eq!(one(&env, &id).await.failures, 0);
    env.stop().await;
}

#[tokio::test]
async fn saving_keeps_to_the_rules_and_a_saved_prompt_is_read_at_its_time() {
    let (env, mut c) = monday().await;
    env.engine()
        .set_prompts(vec![SavedPrompt {
            name: "review".into(),
            text: "Review the changes.\n\n{input}".into(),
        }])
        .await
        .unwrap();
    let good = || draft("x", 1, daily("09:00"));
    let mut bad: Vec<ScheduleDraft> = Vec::new();
    let mut d = good();
    d.name = " ".into();
    bad.push(d);
    let mut d = good();
    d.text = Some("x".repeat(galamay_engine::MAX_SCHEDULE_TEXT_CHARS + 1));
    bad.push(d);
    let mut d = good();
    d.prompt = Some("review".into());
    bad.push(d);
    let mut d = good();
    d.text = None;
    bad.push(d);
    let mut d = good();
    d.text = None;
    d.prompt = Some("nothing".into());
    bad.push(d);
    let mut d = good();
    d.chat = "never-seen".into();
    bad.push(d);
    let mut d = good();
    d.site = "claude".into();
    bad.push(d);
    let mut d = good();
    d.id = Some("s9".into());
    bad.push(d);
    bad.push(draft(
        "x",
        1,
        When::Once {
            at: "2027-01-04T07:59".into(),
        },
    ));
    bad.push(draft("x", 1, When::Hours { hours: 25 }));
    for d in bad {
        env.engine()
            .save_schedule(d.clone())
            .await
            .expect_err(&d.name);
    }
    assert!(
        env.engine()
            .unattended()
            .await
            .unwrap()
            .schedules
            .is_empty()
    );

    let mut d = draft("review", 1, When::Hours { hours: 1 });
    d.text = None;
    d.prompt = Some("review".into());
    let id = env.engine().save_schedule(d.clone()).await.unwrap();
    for _ in 1..galamay_engine::MAX_SCHEDULES {
        env.engine().save_schedule(good()).await.unwrap();
    }
    let full = env.engine().save_schedule(good()).await.unwrap_err();
    assert!(full.to_string().contains("20"), "{full}");
    // Changing one of them is no new one.
    d.id = Some(id.clone());
    d.name = "Review".into();
    env.engine().save_schedule(d).await.unwrap();

    later(&env, 61).await;
    let engine = env.engine();
    let call = engine.run_schedule_now(&id);
    let answer = async {
        let say = c.expect_type("say").await;
        delivered(&env, &mut c, &say, None).await;
        say
    };
    let (r, say) = tokio::join!(call, answer);
    r.unwrap();
    assert_eq!(say["text"], format!("{RUN_NOW}\nReview the changes."));
    env.engine().set_prompts(Vec::new()).await.unwrap();
    later(&env, 61).await;
    let refused = run_now(&env, &mut c, &id).await.unwrap_err();
    assert!(refused.contains("not there any more"), "{refused}");
    env.stop().await;
}

#[tokio::test]
async fn a_record_that_cannot_be_read_sends_nothing() {
    let (mut env, c) = monday().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    c.close().await;
    env.engine.take().unwrap().stop().await;
    std::fs::write(env.data.path().join(UNATTENDED_FILE), "{").unwrap();
    env.restart().await;
    let mut c = env.ready(1).await;
    set(&env, utc("2027-01-04T09:00:00")).await;
    nothing_sent(&mut c).await;
    assert!(
        env.engine()
            .unattended()
            .await
            .unwrap()
            .schedules
            .is_empty()
    );
    env.stop().await;
}

// ---- processes that ended ------------------------------------------------------

/// Starts `count` background processes in chat 1, in one reply, that end a
/// few seconds after their calls were answered, late enough that no result
/// shows the end on a busy computer. Bypass for the calls only,
/// so that no approval is answered.
async fn start_processes(env: &mut Env, c: &mut Client, turn: u64, count: usize) {
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let (program, args) = native("cmd", &["/c".into(), "ping -n 6 127.0.0.1 >nul".into()]);
    let calls: Vec<Value> = (0..count)
        .map(|i| {
            json!({"id": format!("r{turn}-{i}"), "tool": "proc.run", "args": {
                "program": program, "args": args, "cwd": env.dir(),
                "background": true, "wait_secs": 0
            }})
        })
        .collect();
    let st = c.step(1, turn, json!(calls)).await;
    let text = st["text"].as_str().unwrap();
    assert!(!text.contains("status=error"), "{text}");
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
}

async fn start_process(env: &mut Env, c: &mut Client, turn: u64) {
    start_processes(env, c, turn, 1).await;
}

async fn all_ended(env: &Env) {
    // Longer than the usual wait: at a low priority a process takes its time.
    let deadline = tokio::time::Instant::now() + WAIT * 6;
    while env
        .engine()
        .processes()
        .await
        .unwrap()
        .iter()
        .any(|p| p.running)
    {
        assert!(tokio::time::Instant::now() < deadline, "still running");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    ticked(env).await;
}

/// Chat 1 with commands on, and its updates switched on.
async fn away() -> (Env, Client) {
    let (env, c) = monday().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_away_updates("chat1", true).await.unwrap();
    (env, c)
}

async fn resting(env: &Env) -> Option<bool> {
    env.engine()
        .unattended()
        .await
        .unwrap()
        .away
        .iter()
        .find(|a| a.chat == "chat1")
        .map(|a| a.resting)
}

#[tokio::test]
async fn processes_that_ended_are_told_in_one_message_after_30_seconds() {
    let (mut env, mut c) = away().await;
    start_processes(&mut env, &mut c, 1, 2).await;
    all_ended(&env).await;
    nothing_sent(&mut c).await;
    later(&env, 31).await;
    let say = take(&env, &mut c).await;
    let name = if cfg!(windows) { "cmd.exe" } else { "sh" };
    let text = say["text"].as_str().unwrap().replace("CMD.EXE", "cmd.exe");
    assert_eq!(
        text,
        format!(
            "{ENDED}\np1 ended with exit code 0.\np2 ended with exit code 0.\nRead the output with proc.read."
        )
    );
    // Nothing in it is a word the AI chose.
    assert!(!text.to_lowercase().contains(name), "{text}");
    assert_eq!(say["chat"], "chat1");
    let task = env.engine().tasks().await.unwrap()[0].id.clone();
    let rows = serde_json::to_string(&env.engine().journal(&task).await.unwrap()).unwrap();
    assert!(rows.contains("away.say"), "{rows}");

    // Told once: the next results say nothing of them again.
    let st = c
        .step(
            1,
            3,
            json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    assert!(!st["text"].as_str().unwrap().contains("p1 ended"), "{st}");
    later(&env, 3600).await;
    nothing_sent(&mut c).await;
    env.stop().await;
}

#[tokio::test]
async fn off_by_default_and_not_for_what_the_ai_already_knows() {
    let (mut env, mut c) = monday().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    assert!(env.engine().unattended().await.unwrap().away.is_empty());

    // Off: nothing. Nor for an end before it was switched on.
    start_process(&mut env, &mut c, 1).await;
    all_ended(&env).await;
    later(&env, 31).await;
    nothing_sent(&mut c).await;
    env.engine().set_away_updates("chat1", true).await.unwrap();
    later(&env, 31).await;
    nothing_sent(&mut c).await;

    // Stopped by the user.
    start_process(&mut env, &mut c, 2).await;
    env.engine().stop_process("p2").await.unwrap();
    all_ended(&env).await;
    later(&env, 31).await;
    nothing_sent(&mut c).await;

    // The end is in the next results before the message is due.
    start_process(&mut env, &mut c, 3).await;
    all_ended(&env).await;
    let st = c
        .step(
            1,
            4,
            json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    assert!(st["text"].as_str().unwrap().contains("p3"), "{st}");
    later(&env, 31).await;
    nothing_sent(&mut c).await;

    // Switched off while one waits.
    start_process(&mut env, &mut c, 5).await;
    all_ended(&env).await;
    env.engine().set_away_updates("chat1", false).await.unwrap();
    later(&env, 31).await;
    nothing_sent(&mut c).await;
    env.engine()
        .set_away_updates("never-seen", true)
        .await
        .unwrap_err();
    env.stop().await;
}

#[tokio::test]
async fn an_update_waits_15_minutes_for_the_chat_and_is_then_dropped() {
    let (mut env, mut c) = away().await;
    start_process(&mut env, &mut c, 1).await;
    state(&mut c, "busy").await;
    all_ended(&env).await;
    later(&env, 10 * 60).await;
    nothing_sent(&mut c).await;
    state(&mut c, "ready").await;
    take(&env, &mut c).await;

    start_process(&mut env, &mut c, 2).await;
    state(&mut c, "busy").await;
    all_ended(&env).await;
    later(&env, 15 * 60 + 1).await;
    let e = env
        .event(|e| matches!(e, EngineEvent::UnattendedNotice { .. }))
        .await;
    let EngineEvent::UnattendedNotice { what } = e else {
        unreachable!()
    };
    assert!(
        what.contains("p2") && what.contains("still writing"),
        "{what}"
    );
    state(&mut c, "ready").await;
    later(&env, 61).await;
    nothing_sent(&mut c).await;

    // In Bypass it is dropped at once.
    start_process(&mut env, &mut c, 3).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    all_ended(&env).await;
    let e = env
        .event(|e| matches!(e, EngineEvent::UnattendedNotice { .. }))
        .await;
    let EngineEvent::UnattendedNotice { what } = e else {
        unreachable!()
    };
    assert!(what.contains("p3") && what.contains("Bypass"), "{what}");
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    later(&env, 31).await;
    nothing_sent(&mut c).await;
    env.stop().await;
}

/// Sends a message as a control client does.
async fn control_send(env: &Env, text: &str) {
    let args = json!({"tab": 1, "text": text});
    let answer = control_call(env, "galamay_chat_send", args).await;
    assert!(answer.contains("sent"), "{answer}");
}

/// Calls a tool of the control server, and gives back its answer.
async fn control_call(env: &Env, name: &str, args: Value) -> String {
    let ep = env.engine().control_endpoint().unwrap();
    let host = ep
        .url
        .strip_prefix("http://")
        .and_then(|r| r.strip_suffix("/mcp"))
        .unwrap()
        .to_owned();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": args}})
    .to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        ep.token,
        body.len()
    );
    let port = host.rsplit(':').next().unwrap().parse().unwrap();
    raw_http(port, &request).await
}

#[tokio::test]
async fn after_five_in_a_row_it_rests_until_the_user_does_something() {
    let (mut env, mut c) = away().await;
    env.engine()
        .set_control_settings(galamay_engine::ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    let mut turn = 0;
    for i in 1..=5 {
        turn += 1;
        start_process(&mut env, &mut c, turn).await;
        all_ended(&env).await;
        later(&env, 61).await;
        let say = take(&env, &mut c).await;
        // The page reports it as a message of the chat; it is not the user.
        echo(&mut c, &say).await;
        settle().await;
        assert_eq!(resting(&env).await, Some(i == 5));
    }
    // Nor is a control client the user.
    let (_, say) = tokio::join!(control_send(&env, "Go on."), take(&env, &mut c));
    c.user(1, say["text"].as_str().unwrap()).await;
    settle().await;
    assert_eq!(resting(&env).await, Some(true));
    start_process(&mut env, &mut c, 6).await;
    all_ended(&env).await;
    later(&env, 61).await;
    nothing_sent(&mut c).await;

    // The user writes: what still waits goes.
    c.user(1, "What happened?").await;
    take(&env, &mut c).await;
    assert_eq!(resting(&env).await, Some(false));

    // An answer to an approval starts a new row too.
    for turn in 7..=10 {
        start_process(&mut env, &mut c, turn).await;
        all_ended(&env).await;
        later(&env, 61).await;
        take(&env, &mut c).await;
    }
    assert_eq!(resting(&env).await, Some(true));
    c.calls(
        1,
        11,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}}]),
    )
    .await;
    let a = c.approval(1).await;
    c.decide(a["task"].as_str().unwrap(), &["w"], false, "once")
        .await;
    let results = c.send_text(1).await;
    c.deliver(&results).await;
    assert_eq!(resting(&env).await, Some(false));
    env.stop().await;
}

#[tokio::test]
async fn the_switch_goes_with_the_chat() {
    let (mut env, mut c) = away().await;
    c.chat_ready(2).await;
    env.engine().set_away_updates("chat2", true).await.unwrap();
    // Chat 2 has settings of its own, so it stays in the list without a tab.
    env.engine()
        .set_chat_access("chat2", galamay_protocol::access::AccessLevel::ReadOnly)
        .await
        .unwrap();
    c.close().await;
    env.restart().await;
    settle().await;
    let away = env.engine().unattended().await.unwrap().away;
    assert_eq!(away.len(), 1, "{away:?}");
    assert_eq!(away[0].chat, "chat2");

    let mut c = env.ready(1).await;
    env.engine().set_away_updates("chat1", true).await.unwrap();
    c.send(json!({"type": "chat_closed", "tab": 1})).await;
    settle().await;
    assert_eq!(resting(&env).await, None);
    env.stop().await;
}

// ---- what holds when the page types it ------------------------------------------

/// A session of an extension that does not know `now`.
async fn old_extension(env: &mut Env) -> Client {
    let mut c = env.session_without_say_now().await;
    c.chat_ready(1).await;
    c
}

/// A tool call of the AI that waits for approval; its task.
async fn ask_to_write(env: &Env, c: &mut Client) -> String {
    c.calls(
        1,
        1,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}}]),
    )
    .await;
    c.approval(1).await["task"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_say_of_its_own_asks_to_be_typed_at_once() {
    let (env, mut c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    assert_eq!(take(&env, &mut c).await["now"], true);
    later(&env, 61).await;
    {
        let engine = env.engine();
        let call = engine.run_schedule_now(&id);
        tokio::pin!(call);
        loop {
            tokio::select! {
                r = &mut call => { r.unwrap(); break; }
                say = c.expect_type("say") => {
                    assert_eq!(say["now"], true);
                    delivered(&env, &mut c, &say, None).await;
                }
            }
        }
    }
    // A control client's message waits for the page's pace as before.
    later(&env, 61).await;
    env.engine()
        .set_control_settings(galamay_engine::ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    let (_, say) = tokio::join!(control_send(&env, "by hand"), take(&env, &mut c));
    assert!(say.get("now").is_none(), "{say}");
    env.stop().await;
}

#[tokio::test]
async fn an_extension_that_does_not_know_now_gets_no_message_of_its_own() {
    let mut env = Env::new().await;
    env.clock.set_wall_ms(utc("2027-01-04T08:00:00"));
    let mut c = old_extension(&mut env).await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    assert!(env.engine().unattended().await.unwrap().update_extension);
    set(&env, utc("2027-01-04T09:00:00")).await;
    waits(&env, &id, "update the Galamay extension").await;
    nothing_sent(&mut c).await;
    let refused = run_now(&env, &mut c, &id).await.unwrap_err();
    assert!(
        refused.contains("update the Galamay extension"),
        "{refused}"
    );

    // The new one is taken up where the old one left.
    c.close().await;
    let mut c = env.ready(1).await;
    take(&env, &mut c).await;
    assert!(!env.engine().unattended().await.unwrap().update_extension);
    env.stop().await;
}

#[tokio::test]
async fn a_message_of_its_own_seen_in_the_chat_is_not_the_users_act() {
    let (env, mut c) = monday().await;
    env.grant(Access::ReadWrite).await;
    let task = ask_to_write(&env, &mut c).await;
    for line in [SCHEDULED, RUN_NOW, ENDED] {
        let text = json!(format!("{line}\nRun the tests."));
        echo(&mut c, &json!({"text": text})).await;
        c.sync().await;
        settle().await;
        let pending = env.engine().pending_approvals().await.unwrap();
        assert_eq!(pending.len(), 1, "after {line}");
        assert_eq!(pending[0].task, task);
    }
    // The user writing does close it.
    c.user(1, "Stop that.").await;
    c.sync().await;
    settle().await;
    assert!(env.engine().pending_approvals().await.unwrap().is_empty());
    env.stop().await;
}

/// The AI's calls of `turn`, and whether the user is asked about them.
async fn asks(env: &Env, c: &mut Client, turn: u64) -> bool {
    let dir = format!("{}/new{turn}", env.dir());
    c.calls(
        1,
        turn,
        json!([{"id": format!("m{turn}"), "tool": "fs.mkdir", "args": {"path": dir}}]),
    )
    .await;
    c.sync().await;
    settle().await;
    !env.engine().pending_approvals().await.unwrap().is_empty()
}

#[tokio::test]
async fn an_update_does_not_lift_the_users_stop_and_a_schedule_does() {
    let (mut env, mut c) = away().await;
    // A process goes on in the background after its task is done.
    start_process(&mut env, &mut c, 1).await;
    c.reply(1, 2, "It runs.").await;
    c.task_state("done").await;
    c.user(1, "Look around.").await;
    c.step(
        1,
        3,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let tasks = env.engine().tasks().await.unwrap();
    let open = tasks
        .iter()
        .find(|t| t.state == Some(TaskState::Running))
        .unwrap();
    env.engine().stop_task(&open.id).await.unwrap();
    c.task_state("stopped").await;
    all_ended(&env).await;
    later(&env, 31).await;
    let say = take(&env, &mut c).await;
    echo(&mut c, &say).await;
    assert!(!asks(&env, &mut c, 4).await, "an update lifted the stop");

    let id = env
        .engine()
        .save_schedule(draft("later", 1, When::Hours { hours: 24 }))
        .await
        .unwrap();
    // One the page did not type is no request.
    later(&env, 61).await;
    let engine = env.engine();
    let (ran, ()) = tokio::join!(engine.run_schedule_now(&id), async {
        let say = c.expect_type("say").await;
        c.send(delivery(&say, Some("composer_not_found"))).await;
    });
    assert!(ran.is_err());
    assert!(!asks(&env, &mut c, 5).await, "nothing was typed");
    // One that is in the chat is.
    later(&env, 3600).await;
    let engine = env.engine();
    let (ran, ()) = tokio::join!(engine.run_schedule_now(&id), async {
        let say = c.expect_type("say").await;
        echo(&mut c, &say).await;
        c.send(delivery(&say, None)).await;
    });
    ran.unwrap();
    assert!(asks(&env, &mut c, 6).await);
    env.stop().await;
}

// ---- one chat in two tabs -------------------------------------------------------

#[tokio::test]
async fn any_tab_of_the_chat_can_hold_a_message_back() {
    let (env, mut c) = monday().await;
    env.grant(Access::ReadWrite).await;
    let id = env
        .engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    // Tab 2 shows the same chat and is free; tab 1 is not.
    c.new_chat(2, "chat1").await;
    hidden(&mut c, true).await;
    state(&mut c, "busy").await;
    set(&env, utc("2027-01-04T09:00:00")).await;
    waits(&env, &id, "still writing").await;
    nothing_sent(&mut c).await;

    state(&mut c, "ready").await;
    take(&env, &mut c).await;

    // Calls in tab 1 wait for approval.
    let task = ask_to_write(&env, &mut c).await;
    set(&env, utc("2027-01-05T09:00:00")).await;
    waits(&env, &id, "approval").await;
    nothing_sent(&mut c).await;

    // Its task works, then stands paused.
    c.decide(&task, &["w"], false, "once").await;
    let results = c.send_text(1).await;
    later(&env, 1).await;
    waits(&env, &id, "working").await;
    c.fail_delivery(&results, "page_left_during_send").await;
    heard(&env, &mut c).await;
    later(&env, 1).await;
    waits(&env, &id, "paused").await;
    nothing_sent(&mut c).await;
    env.engine().stop_task(&task).await.unwrap();
    take(&env, &mut c).await;
    env.stop().await;
}

// ---- what is not known ----------------------------------------------------------

#[tokio::test]
async fn what_may_have_gone_is_counted_and_never_sent_again() {
    for error in ["not_sent", "page_left_during_send"] {
        let (env, mut c) = monday().await;
        let id = env
            .engine()
            .save_schedule(draft("morning", 1, daily("09:00")))
            .await
            .unwrap();
        set(&env, utc("2027-01-04T09:00:00")).await;
        let say = c.expect_type("say").await;
        delivered(&env, &mut c, &say, Some(error)).await;
        settle().await;
        let last = one(&env, &id).await.last.unwrap();
        assert!(last.why.unwrap().contains("not known"), "{error}");
        // It counts: one a minute.
        let refused = run_now(&env, &mut c, &id).await.unwrap_err();
        assert!(refused.contains("minute"), "{refused}");
        let rows = serde_json::to_string(&env.engine().journal("control").await.unwrap()).unwrap();
        assert!(
            rows.contains("schedule.say") && rows.contains("not known"),
            "{rows}"
        );
        later(&env, 120).await;
        nothing_sent(&mut c).await;

        // "Run now" says so too.
        let said = {
            let engine = env.engine();
            let call = engine.run_schedule_now(&id);
            tokio::pin!(call);
            loop {
                tokio::select! {
                    r = &mut call => break r.unwrap_err().to_string(),
                    say = c.expect_type("say") => {
                        delivered(&env, &mut c, &say, Some(error)).await;
                    }
                }
            }
        };
        assert!(
            said.contains("not known") && said.contains("Look in the chat"),
            "{said}"
        );
        env.stop().await;
    }
}

#[tokio::test]
async fn only_what_was_refused_before_typing_leaves_the_count() {
    for (error, counted) in [
        ("composer_not_found", false),
        ("adapter_stopped", false),
        ("provider_needs_user", false),
        ("tab_not_available", false),
        ("composer_changed", true),
        ("send_button_unavailable", true),
        ("not_inserted", true),
        ("something_new", true),
    ] {
        let (env, mut c) = monday().await;
        let id = env
            .engine()
            .save_schedule(draft("morning", 1, daily("09:00")))
            .await
            .unwrap();
        set(&env, utc("2027-01-04T09:00:00")).await;
        let say = c.expect_type("say").await;
        delivered(&env, &mut c, &say, Some(error)).await;
        settle().await;
        // Within the minute: refused by the limit only when it counted.
        match run_now(&env, &mut c, &id).await {
            Ok(()) => assert!(!counted, "{error}"),
            Err(why) => assert!(counted && why.contains("minute"), "{error}: {why}"),
        }
        env.stop().await;
    }
}

// ---- a file that is not right ----------------------------------------------------

#[tokio::test]
async fn a_saved_entry_that_is_not_valid_is_left_out_and_kept() {
    let (mut env, c) = monday().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    c.close().await;
    env.engine.take().unwrap().stop().await;
    let file = env.data.path().join(UNATTENDED_FILE);
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let good = saved["schedules"][0].clone();
    let mut bad = good.clone();
    bad["id"] = json!("s2");
    bad["when"] = json!({"kind": "hours", "hours": 0});
    bad["progress"] = json!({"since": 0, "next": 0});
    let mut worse = good.clone();
    worse["id"] = json!("s3");
    worse["when"] = json!({"kind": "hours", "hours": 900});
    // Times that are no times at all.
    let mut far = good.clone();
    far["id"] = json!("s4");
    far["when"] = json!({"kind": "hours", "hours": 1});
    far["progress"] = json!({"since": i64::MIN, "next": i64::MIN});
    saved["schedules"] = json!([good, bad, worse, far]);
    saved["sent"] = json!([{"chat": "chat1", "at": i64::MIN}, {"chat": "chat1", "at": i64::MAX}]);
    saved["last_id"] = json!(u64::MAX);
    let written = serde_json::to_vec(&saved).unwrap();
    std::fs::write(&file, &written).unwrap();

    env.restart().await;
    // Read by the app once it has started.
    let said = env.engine().start_warnings().join("\n");
    assert!(said.contains("not valid"), "{said}");
    let ids: Vec<String> = env
        .engine()
        .unattended()
        .await
        .unwrap()
        .schedules
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, ["s1"]);
    let mut c = env.ready(1).await;
    set(&env, utc("2027-01-04T09:00:00")).await;
    take(&env, &mut c).await;
    assert_eq!(
        std::fs::read(env.data.path().join("unattended.damaged.json")).unwrap(),
        written
    );
    // The engine still makes a new one.
    env.engine()
        .save_schedule(draft("evening", 1, daily("18:00")))
        .await
        .unwrap();
    env.stop().await;
}

#[tokio::test]
async fn a_connected_program_has_no_chat_to_type_into() {
    let (env, _c) = monday().await;
    let mut d = draft("morning", 1, daily("09:00"));
    d.site = "program".into();
    d.chat = "program:0123456789abcdef".into();
    let e = env.engine().save_schedule(d).await.unwrap_err().to_string();
    assert!(e.contains("connected program"), "{e}");
    let e = env
        .engine()
        .set_away_updates("program:0123456789abcdef", true)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("connected program"), "{e}");
    env.stop().await;
}

// ---- what the AI does after a message of Galamay's own ----------------------------

/// Chat 1 with a folder that may be changed, in Auto mode: there a delete runs
/// without asking in a task the user started, and asks in a tainted one.
async fn auto_mode() -> (Env, Client) {
    let (env, c) = monday().await;
    env.grant(Access::ReadWrite).await;
    for name in ["a.txt", "b.txt"] {
        env.put(name, "x");
    }
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    (env, c)
}

fn delete(env: &Env, name: &str) -> Value {
    json!([{"id": "d1", "tool": "fs.delete", "args": {"path": env.at(name)}}])
}

/// Denies the delete that is asked about, and lets the AI finish its task.
async fn deny(c: &mut Client, ask: &Value, turn: u64) {
    let task = ask["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["d1"], false, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    c.reply(1, turn, "Done.").await;
    settle().await;
}

/// The user types, and the AI's delete runs as it always did.
async fn a_typed_message_runs_it(env: &Env, c: &mut Client, turn: u64) {
    c.user(1, "Delete b.txt.").await;
    let st = c.step(1, turn, delete(env, "b.txt")).await;
    assert!(st["text"].as_str().unwrap().contains("status=ok"), "{st}");
    assert!(!env.path("b.txt").exists());
}

/// The page's report of a message it typed for the app.
async fn echo(c: &mut Client, say: &Value) {
    c.send(json!({"type": "user_message", "tab": 1, "text": say["text"], "own": true}))
        .await;
}

#[tokio::test]
async fn a_task_after_a_schedule_asks_as_a_tainted_one_does() {
    let (env, mut c) = auto_mode().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = take(&env, &mut c).await;
    echo(&mut c, &say).await;
    c.calls(1, 1, delete(&env, "a.txt")).await;
    let ask = c.approval(1).await;
    assert!(env.path("a.txt").exists());
    // Galamay's own words are not shown as the user's.
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending[0].asked, None);
    let task = env.engine().tasks().await.unwrap()[0].clone();
    assert_eq!(task.goal, "Scheduled message: morning");
    env.engine()
        .set_control_settings(galamay_engine::ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    let read = control_call(&env, "galamay_chat_read", json!({"tab": 1})).await;
    assert!(!read.contains("Run the tests."), "{read}");
    deny(&mut c, &ask, 2).await;
    a_typed_message_runs_it(&env, &mut c, 3).await;
    env.stop().await;
}

#[tokio::test]
async fn a_task_the_user_began_is_tainted_by_a_reply_to_a_schedule() {
    let (env, mut c) = auto_mode().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    // The user's own task stays open: its results are typed, nothing more yet.
    c.user(1, "Look around.").await;
    c.step(
        1,
        1,
        json!([{"id": "l1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = take(&env, &mut c).await;
    echo(&mut c, &say).await;
    c.calls(1, 2, delete(&env, "a.txt")).await;
    let ask = c.approval(1).await;
    assert!(env.path("a.txt").exists());
    deny(&mut c, &ask, 3).await;
    a_typed_message_runs_it(&env, &mut c, 4).await;
    env.stop().await;
}

#[tokio::test]
async fn a_task_after_an_update_asks_as_a_tainted_one_does() {
    let (mut env, mut c) = away().await;
    env.put("a.txt", "x");
    start_process(&mut env, &mut c, 1).await;
    c.reply(1, 2, "Started.").await;
    all_ended(&env).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    later(&env, 31).await;
    let say = take(&env, &mut c).await;
    echo(&mut c, &say).await;
    c.calls(1, 3, delete(&env, "a.txt")).await;
    let ask = c.approval(1).await;
    assert!(env.path("a.txt").exists());
    let task = ask["task"].as_str().unwrap();
    let tasks = env.engine().tasks().await.unwrap();
    let goal = &tasks.iter().find(|t| t.id == task).unwrap().goal;
    assert_eq!(goal, "Update after a process ended");
    env.stop().await;
}

#[tokio::test]
async fn a_restart_between_the_message_and_the_reply_changes_nothing() {
    let (mut env, mut c) = auto_mode().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    take(&env, &mut c).await;
    c.close().await;
    env.restart().await;
    let mut c = env.ready(1).await;
    c.calls(1, 1, delete(&env, "a.txt")).await;
    let ask = c.approval(1).await;
    deny(&mut c, &ask, 2).await;
    assert!(env.path("a.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_message_that_was_never_typed_taints_nothing() {
    let (env, mut c) = auto_mode().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = c.expect_type("say").await;
    delivered(&env, &mut c, &say, Some("chat_busy")).await;
    settle().await;
    let st = c.step(1, 1, delete(&env, "a.txt")).await;
    assert!(st["text"].as_str().unwrap().contains("status=ok"), "{st}");
    env.stop().await;
}

#[tokio::test]
async fn a_line_copied_by_the_user_is_the_users_message() {
    let (env, mut c) = auto_mode().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = take(&env, &mut c).await;
    let sent = say["text"].as_str().unwrap();
    echo(&mut c, &say).await;
    c.calls(1, 1, delete(&env, "a.txt")).await;
    c.approval(1).await;
    // The first line alone, with words of their own, is what the user wrote.
    let first = sent.lines().next().unwrap();
    c.user(1, &format!("{first}\nstop")).await;
    c.sync().await;
    assert!(env.engine().pending_approvals().await.unwrap().is_empty());
    assert!(env.path("a.txt").exists());
    env.stop().await;
}

// ---- busy, and changed meanwhile ------------------------------------------------

#[tokio::test]
async fn a_busy_chat_does_not_bring_back_the_old_time_of_a_changed_schedule() {
    let (env, mut c) = monday().await;
    let id = env
        .engine()
        .save_schedule(draft("often", 1, When::Hours { hours: 1 }))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = c.expect_type("say").await;
    let mut d = draft("often", 1, When::Hours { hours: 5 });
    d.id = Some(id.clone());
    env.engine().save_schedule(d).await.unwrap();
    delivered(&env, &mut c, &say, Some("chat_busy")).await;
    settle().await;
    env.advance(Duration::from_secs(31)).await;
    nothing_sent(&mut c).await;
    assert_eq!(one(&env, &id).await.next, Some(utc("2027-01-04T14:00:00")));
    env.stop().await;
}

/// The user wrote while the page had not typed the scheduled message yet:
/// it goes in after theirs, and the reply to it is still nobody's asking.
#[tokio::test]
async fn a_schedule_typed_after_the_users_message_still_asks() {
    let (env, mut c) = auto_mode().await;
    env.engine()
        .save_schedule(draft("morning", 1, daily("09:00")))
        .await
        .unwrap();
    set(&env, utc("2027-01-04T09:00:00")).await;
    let say = c.expect_type("say").await;
    c.user(1, "thanks").await;
    echo(&mut c, &say).await;
    delivered(&env, &mut c, &say, None).await;
    c.calls(1, 1, delete(&env, "a.txt")).await;
    let ask = c.approval(1).await;
    assert!(env.path("a.txt").exists());
    deny(&mut c, &ask, 2).await;
    a_typed_message_runs_it(&env, &mut c, 3).await;
    env.stop().await;
}

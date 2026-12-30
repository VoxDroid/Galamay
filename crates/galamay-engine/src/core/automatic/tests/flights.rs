//! Messages Galamay sends by itself, from the moment one is sent until the
//! page says what became of it, and when the record of it cannot be kept.

use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::super::*;
use crate::core::tests::rig::Rig;
use crate::unattended::UNATTENDED_FILE;

/// A session with tab 1 on `chat1`, which the user switched process updates
/// on for.
fn away() -> Rig {
    let mut r = Rig::ready();
    set_away(&mut r, "chat1", true).unwrap();
    r.sent();
    r.emitted();
    r
}

fn set_away(r: &mut Rig, chat: &str, on: bool) -> Result<(), EngineError> {
    let (reply, mut answer) = oneshot::channel();
    r.core.on_auto(Request::SetAway {
        chat: chat.into(),
        on,
        reply,
    });
    answer.try_recv().unwrap()
}

fn draft(text: &str) -> ScheduleDraft {
    ScheduleDraft {
        id: None,
        name: "Check".into(),
        text: Some(text.into()),
        prompt: None,
        site: "chatgpt".into(),
        chat: "chat1".into(),
        when: When::Hours { hours: 1 },
    }
}

fn save(r: &mut Rig, draft: ScheduleDraft) -> Result<String, EngineError> {
    let (reply, mut answer) = oneshot::channel();
    r.core.on_auto(Request::Save { draft, reply });
    answer.try_recv().unwrap()
}

fn pause(r: &mut Rig, id: &str, paused: bool) -> Result<(), EngineError> {
    let (reply, mut answer) = oneshot::channel();
    r.core.on_auto(Request::Pause {
        id: id.into(),
        paused,
        reply,
    });
    answer.try_recv().unwrap()
}

fn run_now(r: &mut Rig, id: &str) -> oneshot::Receiver<Result<(), EngineError>> {
    let (reply, answer) = oneshot::channel();
    r.core.on_auto(Request::RunNow {
        id: id.into(),
        reply,
    });
    answer
}

/// The `say` that went out, if one did.
fn said(r: &mut Rig) -> Option<Value> {
    r.sent_of("say").pop()
}

fn page(r: &mut Rig, say: &Value, error: Option<&str>) {
    let mut m = json!({"type": "delivery", "re": say["id"], "ok": error.is_none()});
    if let Some(e) = error {
        m["error"] = json!(e);
    }
    r.frame(m);
    r.core.take_answers();
}

fn user(r: &mut Rig, text: &str) {
    r.frame(json!({"type": "user_message", "tab": 1, "text": text}));
}

fn notices(r: &mut Rig) -> Vec<String> {
    r.emitted()
        .into_iter()
        .filter_map(|e| match e {
            EngineEvent::UnattendedNotice { what } => Some(what),
            _ => None,
        })
        .collect()
}

/// From now on the record cannot be written.
fn break_record(r: &Rig) {
    let file = r.data.path().join(UNATTENDED_FILE);
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir_all(file.join("in-the-way")).unwrap();
}

/// A process `p<n>` of `chat` that ended and was noticed just now.
fn ended(r: &mut Rig, n: u64, chat: &str) {
    let noticed = Noticed {
        end: EndedProc {
            n,
            id: format!("p{n}"),
            chat: chat.into(),
            how: "ended with exit code 0".into(),
            at: Instant::now(),
        },
        at: r.core.now(),
        wall: r.core.wall(),
    };
    r.core.auto.ends.insert(n, noticed);
}

/// Time for ends to be gathered, then the message about them goes out.
fn tell(r: &mut Rig, chat: &str) -> Option<Value> {
    r.clock.advance(GATHER);
    let (now, wall) = (r.core.now(), r.core.wall());
    r.core.tell_of_ends(chat, now, wall);
    said(r)
}

#[test]
fn a_chat_is_named_by_its_title_its_site_or_neither() {
    let mut label = ChatLabel {
        title: Some("t".repeat(80)),
        site_name: Some("Site".into()),
        ..ChatLabel::default()
    };
    assert_eq!(
        chat_name(&label),
        format!("\"{}\"", clip(&"t".repeat(80), 60))
    );
    label.title = None;
    assert_eq!(chat_name(&label), "Site");
    label.site_name = None;
    assert_eq!(chat_name(&label), "a chat");
}

fn typed(chat: &str, words: &str) -> Typed {
    Typed {
        tab: 9,
        chat: chat.into(),
        words: words.into(),
        was: None,
    }
}

/// The echoes of control clients are remembered, the newest thirty-two.
#[tokio::test]
async fn only_the_newest_control_texts_are_known_as_echoes() {
    let mut r = Rig::ready();
    for n in 0..=OTHERS_MAX {
        r.core
            .auto
            .sent_for_another(typed("chat1", &format!("text {n}")));
    }
    let mark = |r: &mut Rig| {
        r.core
            .auto
            .store
            .data
            .alone
            .insert("chat1".into(), "A task".into());
    };
    mark(&mut r);
    user(&mut r, &format!("text {OTHERS_MAX}"));
    assert_eq!(r.core.alone(1), Some("A task"), "an echo is not the user");
    // The oldest is forgotten: the same words are now the user's.
    user(&mut r, "text 0");
    assert_eq!(r.core.alone(1), None);
    assert_eq!(r.core.alone(99), None);
}

#[tokio::test]
async fn a_record_that_cannot_be_written_is_warned_about() {
    let mut r = Rig::ready();
    break_record(&r);
    r.core.keep();
    assert!(r.warnings()[0].contains("could not be saved"));
    assert!(matches!(
        set_away(&mut r, "chat1", true),
        Err(EngineError::Refused(why)) if why.starts_with("Not saved:")
    ));
    assert!(r.core.auto.store.data.away.is_empty());
}

#[tokio::test]
async fn the_updates_switch_takes_only_chats_that_are_there() {
    let mut r = away();
    let program = format!("{PROGRAM_CHAT}x");
    assert!(set_away(&mut r, &program, true).is_err());
    assert!(set_away(&mut r, "nowhere", true).is_err());
    ended(&mut r, 1, "chat1");
    // The user writes there with nothing sent in a row: nothing to reset.
    r.emitted();
    r.core.user_answered(1);
    assert!(r.emitted().is_empty());
    set_away(&mut r, "chat1", false).unwrap();
    assert!(r.core.auto.ends.is_empty(), "what waited is dropped");
    assert!(r.core.auto.on_since.is_empty());
}

#[tokio::test]
async fn a_schedule_is_saved_paused_and_let_go_on() {
    let mut r = Rig::ready();
    assert!(matches!(
        pause(&mut r, "s9", true),
        Err(EngineError::Refused(_))
    ));
    assert!(r.core.auto.revisions.is_empty());
    assert!(run_now(&mut r, "s9").try_recv().unwrap().is_err());

    // The number that would come next is taken: another is found.
    let first = save(&mut r, draft("a")).unwrap();
    r.core.auto.store.data.last_id = 0;
    let second = save(&mut r, draft("b")).unwrap();
    assert_ne!(first, second);

    // A chat whose tab and settings are gone keeps its name for a change.
    r.frame(json!({"type": "chat_closed", "tab": 1}));
    let mut change = draft("c");
    change.id = Some(first.clone());
    assert_eq!(save(&mut r, change).unwrap(), first);

    // A one-time message whose time passed while paused is not sent late.
    let soon = jiff::Timestamp::from_millisecond(r.core.wall() + 3_600_000)
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .strftime("%Y-%m-%dT%H:%M")
        .to_string();
    r.chat_ready(1, "chat1");
    let mut once = draft("d");
    once.when = When::Once { at: soon };
    let once = save(&mut r, once).unwrap();
    pause(&mut r, &once, true).unwrap();
    r.clock.advance(Duration::from_secs(7_200));
    pause(&mut r, &once, false).unwrap();
    assert!(r.core.schedule(&once).unwrap().progress.done);
    r.core.tick_schedules();
    assert!(said(&mut r).is_none_or(|s| !s["text"].as_str().unwrap().ends_with("\nd")));
}

#[tokio::test]
async fn a_message_that_cannot_be_made_is_refused() {
    let mut r = Rig::ready();
    let id = save(&mut r, draft("a")).unwrap();
    let mut s = r.core.schedule(&id).unwrap().clone();
    for (text, why) in [
        (None, "it has no message"),
        (Some("  \n ".to_owned()), "its message is empty"),
        (Some("x".repeat(MAX_SAY_CHARS)), "too long"),
    ] {
        s.text = text;
        let got = r.core.words_of_schedule(&s, SCHEDULED_LINE).unwrap_err();
        assert!(got.contains(why), "{got}");
    }
    // A schedule whose message went bad is marked failed, not sent.
    r.core.schedule_mut(&id).unwrap().text = Some(" ".into());
    r.clock.advance(Duration::from_secs(3_601));
    r.emitted();
    r.core.tick_schedules();
    assert_eq!(said(&mut r), None);
    assert!(notices(&mut r)[0].contains("failed: its message is empty"));
    // What is not there is not marked.
    r.core.not_run("s9", None, RunResult::Failed, "x".into());
    r.core.ran("s9", 0, None);
    assert!(notices(&mut r).is_empty());
}

#[tokio::test]
async fn nothing_goes_while_a_message_is_on_its_way() {
    let mut r = Rig::ready();
    let id = save(&mut r, draft("a")).unwrap();
    let mut first = run_now(&mut r, &id);
    let say = said(&mut r).unwrap();
    let mut second = run_now(&mut r, &id);
    let refused = second.try_recv().unwrap().unwrap_err().to_string();
    assert!(refused.contains("on its way"), "{refused}");
    // The schedule's own time comes while the first is still out.
    r.clock.advance(Duration::from_secs(3_601));
    r.core.tick_schedules();
    assert_eq!(said(&mut r), None);
    page(&mut r, &say, None);
    first.try_recv().unwrap().unwrap();
}

/// A message is only typed when the record of it was written first.
#[tokio::test]
async fn nothing_is_typed_without_a_record_of_it() {
    let mut r = away();
    let id = save(&mut r, draft("a")).unwrap();
    ended(&mut r, 1, "chat1");
    break_record(&r);
    let refused = run_now(&mut r, &id).try_recv().unwrap().unwrap_err();
    assert!(refused.to_string().contains(NOT_KEPT), "{refused}");
    assert_eq!(said(&mut r), None);
    assert!(r.core.auto.store.data.sent.is_empty());

    assert_eq!(tell(&mut r, "chat1"), None);
    assert!(r.core.auto.ends.contains_key(&1), "still to be told");

    r.clock.advance(Duration::from_secs(3_600));
    r.core.tick_schedules();
    assert_eq!(said(&mut r), None);
    assert_eq!(r.core.auto.waiting[&id], NOT_KEPT);
}

/// A lost answer leaves it unknown whether the text went: the user is told
/// to look, and nothing is sent again.
#[tokio::test]
async fn a_lost_answer_is_not_known_and_not_sent_again() {
    let mut r = Rig::ready();
    let id = save(&mut r, draft("a")).unwrap();
    let mut answer = run_now(&mut r, &id);
    said(&mut r).unwrap();
    // The core forgets the `say` without an answer.
    r.core.says.clear();
    r.core.take_answers();
    let why = answer.try_recv().unwrap().unwrap_err().to_string();
    assert_eq!(why, EngineError::NoAnswer(NOT_KNOWN.into()).to_string());
    assert!(r.core.auto.flights.is_empty());
    assert!(r.core.auto.store.data.unconfirmed.contains("chat1"));
    assert_eq!(r.core.auto.store.data.sent.len(), 1, "it counts");
}

#[tokio::test]
async fn word_of_ended_processes_that_the_page_could_not_take_is_kept() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    let say = tell(&mut r, "chat1").unwrap();
    assert!(
        say["text"]
            .as_str()
            .unwrap()
            .contains("p1 ended with exit code 0.")
    );
    assert_eq!(r.core.auto.store.data.away["chat1"].in_a_row, 1);
    page(&mut r, &say, Some(CHAT_BUSY));
    assert!(r.core.auto.ends.contains_key(&1));
    assert_eq!(r.core.auto.store.data.away["chat1"].in_a_row, 0);
    assert!(r.core.auto.finished.is_empty());
}

#[tokio::test]
async fn the_user_is_told_when_the_ai_was_not_told_of_an_end() {
    for (error, words) in [
        ("composer_not_found", "was not told that a process ended"),
        (
            PAGE_LEFT_DURING_SEND,
            "may not have been told that a process ended",
        ),
    ] {
        let mut r = away();
        ended(&mut r, 1, "chat1");
        let say = tell(&mut r, "chat1").unwrap();
        r.emitted();
        page(&mut r, &say, Some(error));
        let told = notices(&mut r);
        assert!(told[0].contains(words), "{error}: {told:?}");
        // Not sent again, whatever happened.
        assert!(r.core.auto.ends.is_empty());
        assert!(r.core.auto.finished.contains(&1));
    }
}

/// What the page said nothing of is put back as it was: the mark an earlier
/// message left stays.
#[tokio::test]
async fn a_message_not_typed_leaves_the_earlier_mark() {
    let mut r = away();
    r.core
        .auto
        .store
        .data
        .alone
        .insert("chat1".into(), "Earlier".into());
    ended(&mut r, 1, "chat1");
    let say = tell(&mut r, "chat1").unwrap();
    page(&mut r, &say, Some("composer_not_found"));
    assert_eq!(r.core.alone(1), Some("Earlier"));
    assert!(r.core.auto.store.data.unconfirmed.is_empty());
}

/// Two messages out to one chat (the second after the page was taken not to
/// answer): the first answer leaves the chat waiting for the second.
#[tokio::test]
async fn a_chat_stays_unconfirmed_while_another_message_is_out() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    let first = tell(&mut r, "chat1").unwrap();
    ended(&mut r, 2, "chat1");
    r.clock.advance(Duration::from_secs(61));
    let second = tell(&mut r, "chat1");
    let second = second.unwrap_or_else(|| {
        let what = What::Ended { told: Vec::new() };
        assert!(
            r.core
                .dispatch(1, "again".into(), "a test", what, |_| {})
                .is_ok()
        );
        said(&mut r).unwrap()
    });
    page(&mut r, &first, None);
    assert!(r.core.auto.store.data.unconfirmed.contains("chat1"));
    // The page reports the second as typed: now nothing is waited for.
    user_own(&mut r, second["text"].as_str().unwrap());
    assert!(!r.core.auto.store.data.unconfirmed.contains("chat1"));
}

fn user_own(r: &mut Rig, text: &str) {
    r.frame(json!({"type": "user_message", "tab": 1, "text": text, "own": true}));
}

/// The user wrote while the message was on its way, and it never went in:
/// what they wrote gives the chat back.
#[tokio::test]
async fn the_users_message_gives_the_chat_back_when_nothing_went_in() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    let say = tell(&mut r, "chat1").unwrap();
    user(&mut r, "I am here.");
    assert_eq!(r.core.alone(1), Some("Update after a process ended"));
    page(&mut r, &say, Some("composer_changed"));
    assert_eq!(r.core.alone(1), None);
}

/// The page reports the message it typed before its answer comes, or another
/// text of an earlier one: each is told apart by its words.
#[tokio::test]
async fn a_report_of_an_earlier_message_is_told_from_this_one() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    let say = tell(&mut r, "chat1").unwrap();
    r.core.auto.flights[0].earlier = true;
    user_own(&mut r, "Some earlier words, drawn late.");
    assert!(!r.core.auto.flights[0].heard);
    assert!(!r.core.auto.flights[0].earlier);
    user_own(&mut r, say["text"].as_str().unwrap());
    assert!(r.core.auto.flights[0].heard);
    // A tab that could not show it yet: it is in the chat all the same.
    r.emitted();
    page(&mut r, &say, Some(TAKEN_TAB_HIDDEN));
    assert!(r.core.auto.finished.contains(&1));
    assert!(notices(&mut r).is_empty());
}

/// The chat gets a new name while a message is on its way: what waits for it
/// goes along.
#[tokio::test]
async fn what_is_on_its_way_follows_a_renamed_chat() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    tell(&mut r, "chat1").unwrap();
    r.core.carry_say("chat1", "chat-new");
    assert_eq!(r.core.auto.flights[0].chat, "chat-new");
    assert!(r.core.auto.store.data.alone.contains_key("chat-new"));
    assert!(r.core.auto.store.data.unconfirmed.contains("chat-new"));
    // A chat with nothing of Galamay's own carries nothing.
    let before = r.core.auto.store.data.clone();
    r.core.carry_say("other", "other-new");
    assert_eq!(r.core.auto.store.data, before);
}

/// More than ten ends that cannot be told are named as ten and the rest
/// counted, for a chat that has no tab too.
#[tokio::test]
async fn many_ends_that_cannot_be_told_are_counted() {
    let mut r = away();
    for n in 1..=12 {
        ended(&mut r, n, "gone");
    }
    // No tab shows the chat, and they waited too long.
    r.clock
        .advance(Duration::from_millis(u64::try_from(WAIT_MS).unwrap()));
    r.emitted();
    assert_eq!(tell(&mut r, "gone"), None);
    let told = notices(&mut r);
    assert!(
        told[0].starts_with("The AI in a chat was not told that p1,"),
        "{told:?}"
    );
    assert!(told[0].contains("p10, 2 more ended"), "{told:?}");
}

/// An end that waited too long is given up on, though the chat is free now.
#[tokio::test]
async fn an_end_that_waited_too_long_is_not_told_late() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    r.clock
        .advance(Duration::from_millis(u64::try_from(WAIT_MS).unwrap()));
    r.emitted();
    assert_eq!(tell(&mut r, "chat1"), None);
    assert!(notices(&mut r)[0].contains(NOT_RUNNING));
}

#[tokio::test]
async fn a_schedule_is_not_moved_to_a_chat_galamay_does_not_know() {
    let mut r = Rig::ready();
    let id = save(&mut r, draft("a")).unwrap();
    let mut change = draft("b");
    change.id = Some(id.clone());
    change.chat = "nowhere".into();
    let refused = save(&mut r, change).unwrap_err().to_string();
    assert!(refused.contains("not one Galamay knows"), "{refused}");
    assert_eq!(r.core.schedule(&id).unwrap().chat.chat, "chat1");
}

/// Pausing twice keeps a schedule paused, and a one-time message that goes on
/// before its time is still to be sent.
#[tokio::test]
async fn a_one_time_message_that_goes_on_in_time_is_still_due() {
    let mut r = Rig::ready();
    let soon = jiff::Timestamp::from_millisecond(r.core.wall() + 3_600_000)
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .strftime("%Y-%m-%dT%H:%M")
        .to_string();
    let mut once = draft("d");
    once.when = When::Once { at: soon };
    let id = save(&mut r, once).unwrap();
    pause(&mut r, &id, true).unwrap();
    pause(&mut r, &id, true).unwrap();
    assert!(r.core.schedule(&id).unwrap().paused);
    pause(&mut r, &id, false).unwrap();
    let s = r.core.schedule(&id).unwrap();
    assert!(!s.paused && !s.progress.done);
}

/// The switch stays as it is when it is switched on again, and a chat with
/// settings of its own takes it without a tab.
#[tokio::test]
async fn the_updates_switch_keeps_its_start_and_takes_a_chat_without_a_tab() {
    let mut r = away();
    let since = r.core.auto.on_since["chat1"];
    set_away(&mut r, "chat1", true).unwrap();
    assert_eq!(r.core.auto.on_since["chat1"], since);
    r.core
        .chats
        .set_level("chat1", None, AccessLevel::Full)
        .unwrap();
    set_away(&mut r, "chat1", false).unwrap();
    r.frame(json!({"type": "chat_closed", "tab": 1}));
    set_away(&mut r, "chat1", true).unwrap();
    assert!(r.core.auto.store.data.away.contains_key("chat1"));
}

/// What the user writes, and what the page answers, in one chat leaves a
/// message that is on its way to another as it is.
#[tokio::test]
async fn one_chat_leaves_a_message_to_another_alone() {
    let mut r = away();
    r.chat_ready(2, "chat2");
    set_away(&mut r, "chat2", true).unwrap();
    ended(&mut r, 1, "chat1");
    ended(&mut r, 2, "chat2");
    let first = tell(&mut r, "chat1").unwrap();
    let second = tell(&mut r, "chat2").unwrap();
    assert!(r.core.in_flight(1) && r.core.in_flight(2) && !r.core.in_flight(3));
    user(&mut r, "I am here.");
    let spoke: Vec<bool> = r.core.auto.flights.iter().map(|f| f.spoke).collect();
    assert_eq!(spoke, [true, false]);
    page(&mut r, &first, None);
    assert!(!r.core.auto.store.data.unconfirmed.contains("chat1"));
    assert!(r.core.auto.store.data.unconfirmed.contains("chat2"));
    let words = second["text"].as_str().unwrap();
    r.frame(json!({"type": "user_message", "tab": 2, "text": words, "own": true}));
    assert!(!r.core.auto.store.data.unconfirmed.contains("chat2"));
}

/// A conversation that still waits for a message keeps waiting under its new
/// name.
#[tokio::test]
async fn a_wait_without_a_mark_follows_a_renamed_chat() {
    let mut r = Rig::ready();
    r.core.auto.store.data.unconfirmed.insert("chat1".into());
    r.core.carry_say("chat1", "chat-new");
    assert!(r.core.auto.store.data.unconfirmed.contains("chat-new"));
    assert!(!r.core.auto.store.data.alone.contains_key("chat-new"));
}

/// The user wrote while the message was on its way and the page never typed
/// it: it counts for nothing, and the chat is the user's.
#[tokio::test]
async fn a_message_the_page_never_typed_counts_for_nothing_after_the_user_wrote() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    let say = tell(&mut r, "chat1").unwrap();
    user(&mut r, "I am here.");
    page(&mut r, &say, Some("composer_not_found"));
    assert_eq!(r.core.alone(1), None);
    assert!(r.core.auto.store.data.sent.is_empty());
    assert!(r.core.auto.store.data.unconfirmed.is_empty());
}

/// An earlier message may still arrive: a later one that was not typed does
/// not end the wait for it, and the chat stays Galamay's until then.
#[tokio::test]
async fn a_message_not_typed_keeps_the_wait_for_an_earlier_one() {
    for user_writes in [false, true] {
        let mut r = Rig::ready();
        let id = save(&mut r, draft("a")).unwrap();
        let mut first = run_now(&mut r, &id);
        said(&mut r).unwrap();
        r.core.says.clear();
        r.core.take_answers();
        assert!(first.try_recv().unwrap().is_err());
        r.clock.advance(Duration::from_secs(61));
        let mut second = run_now(&mut r, &id);
        let say = said(&mut r).unwrap();
        if user_writes {
            user(&mut r, "I am here.");
        }
        page(&mut r, &say, Some("composer_not_found"));
        assert!(second.try_recv().unwrap().is_err());
        assert_eq!(
            r.core.auto.store.data.unconfirmed.contains("chat1"),
            !user_writes
        );
        assert!(r.core.alone(1).is_some(), "the first may be in the chat");
    }
}

/// The schedule was changed while its message was on its way: a page that was
/// busy does not put the old time back.
#[tokio::test]
async fn a_changed_schedule_keeps_its_change_when_the_page_was_busy() {
    for changed in [false, true] {
        let mut r = Rig::ready();
        let id = save(&mut r, draft("a")).unwrap();
        let start = r.core.schedule(&id).unwrap().progress.clone();
        r.clock.advance(Duration::from_secs(3_601));
        r.core.tick_schedules();
        let say = said(&mut r).unwrap();
        if changed {
            let mut change = draft("b");
            change.id = Some(id.clone());
            change.when = When::Hours { hours: 5 };
            save(&mut r, change).unwrap();
        }
        let before_answer = r.core.schedule(&id).unwrap().progress.clone();
        page(&mut r, &say, Some(CHAT_BUSY));
        let now = r.core.schedule(&id).unwrap().progress.clone();
        assert_eq!(now, if changed { before_answer } else { start });
    }
}

#[tokio::test]
async fn updates_switched_off_while_a_message_is_out_are_not_counted_back() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    let say = tell(&mut r, "chat1").unwrap();
    set_away(&mut r, "chat1", false).unwrap();
    page(&mut r, &say, Some(CHAT_BUSY));
    assert!(r.core.auto.store.data.away.is_empty());
}

/// A time that comes while the schedule's last message is still out does not
/// send it again, and another schedule of the chat waits its turn.
#[tokio::test]
async fn a_schedule_is_not_sent_twice_while_its_message_is_out() {
    let mut r = Rig::ready();
    let first = save(&mut r, draft("first")).unwrap();
    let second = save(&mut r, draft("second")).unwrap();
    r.clock.advance(Duration::from_secs(3_601));
    r.core.tick_schedules();
    let say = said(&mut r).unwrap();
    assert!(say["text"].as_str().unwrap().ends_with("first"));
    r.clock.advance(Duration::from_secs(3_601));
    r.core.tick_schedules();
    assert_eq!(said(&mut r), None);
    assert!(r.core.auto.waiting[&second].contains("on its way"));
    assert!(!r.core.auto.waiting.contains_key(&first));
    page(&mut r, &say, None);
    r.clock.advance(Duration::from_secs(61));
    r.core.tick_schedules();
    let next = said(&mut r).unwrap();
    assert!(next["text"].as_str().unwrap().ends_with("first"), "{next}");
}

/// An extension that takes nothing more: nothing counts as sent, and the
/// chat is left as it was.
#[tokio::test]
async fn a_message_that_cannot_be_queued_counts_nothing() {
    let mut r = Rig::new();
    r.connect_with(1, 64);
    r.chat_ready(1, "chat1");
    let id = save(&mut r, draft("a")).unwrap();
    while r.core.session.as_ref().is_some_and(|s| s.tx.capacity() > 0) {
        r.core.push(Outbound::Text("{}".into()));
    }
    let mut answer = run_now(&mut r, &id);
    r.core.take_answers();
    let why = answer.try_recv().unwrap().unwrap_err().to_string();
    assert!(why.contains("could not queue"), "{why}");
    assert!(r.core.auto.store.data.sent.is_empty());
    assert!(r.core.auto.store.data.unconfirmed.is_empty());
    assert_eq!(r.core.alone(1), None);
}

/// A schedule removed while its message is on its way stays removed,
/// whatever the page says.
#[tokio::test]
async fn a_schedule_removed_while_its_message_is_out_stays_removed() {
    for error in [None, Some(CHAT_BUSY)] {
        let mut r = Rig::ready();
        let id = save(&mut r, draft("a")).unwrap();
        r.clock.advance(Duration::from_secs(3_601));
        r.core.tick_schedules();
        let say = said(&mut r).unwrap();
        let (reply, mut removed) = oneshot::channel();
        r.core.on_auto(Request::Remove {
            id: id.clone(),
            reply,
        });
        removed.try_recv().unwrap().unwrap();
        page(&mut r, &say, error);
        assert!(r.core.schedule(&id).is_none());
        assert!(r.core.auto.flights.is_empty());
    }
}

/// An end that was noticed is let go once the user switches updates off.
#[tokio::test]
async fn an_end_is_not_kept_after_updates_are_switched_off() {
    let mut r = away();
    ended(&mut r, 1, "chat1");
    set_away(&mut r, "chat1", false).unwrap();
    r.core.tick_ended();
    assert!(r.core.auto.ends.is_empty());
    assert_eq!(said(&mut r), None);
}

/// A message the app itself refused or lost, as the tick finds it: no `say`
/// went out for it.
fn refused_here(r: &mut Rig, earlier: bool, spoke: bool) -> Flight {
    let at = r.core.wall();
    r.core.auto.store.count("chat1", at);
    r.core
        .auto
        .store
        .data
        .alone
        .insert("chat1".into(), "A task".into());
    r.core.auto.store.data.unconfirmed.insert("chat1".into());
    let (_, answer) = oneshot::channel();
    Flight {
        what: What::Ended { told: Vec::new() },
        tab: 1,
        chat: "chat1".into(),
        task: "control".into(),
        at,
        mark: ("A task".into(), None),
        text: "words".into(),
        heard: false,
        spoke,
        earlier,
        say: None,
        code: None,
        answer,
    }
}

/// A chat that was busy when the message was to go is left alone for a while,
/// and nothing is counted against it.
#[tokio::test]
async fn a_message_refused_because_the_chat_was_busy_holds_the_chat() {
    let mut r = away();
    let flight = refused_here(&mut r, false, false);
    let busy = format!("The chat is busy ({CHAT_BUSY}).");
    r.core.answered(flight, Err(EngineError::Refused(busy)));
    assert_eq!(r.core.auto.held["chat1"], r.core.now() + BUSY_HOLD);
    assert!(r.core.auto.store.data.sent.is_empty());
    assert_eq!(r.core.alone(1), None);
}

/// Where it is not known whether the text went, it counts and the chat keeps
/// its mark.
#[tokio::test]
async fn a_message_whose_answer_was_lost_without_a_say_still_counts() {
    let mut r = away();
    let flight = refused_here(&mut r, false, false);
    r.core
        .answered(flight, Err(EngineError::NoAnswer("lost".into())));
    assert_eq!(r.core.auto.store.data.sent.len(), 1);
    assert_eq!(r.core.alone(1), Some("A task"));
    assert!(r.core.auto.store.data.unconfirmed.contains("chat1"));
}

/// What the user wrote gives the chat back only when no earlier message of
/// Galamay's may still go in after it.
#[tokio::test]
async fn an_earlier_message_that_may_still_arrive_keeps_the_chats_mark() {
    for earlier in [true, false] {
        let mut r = away();
        let flight = refused_here(&mut r, earlier, true);
        r.core
            .answered(flight, Err(EngineError::Refused("no".into())));
        assert_eq!(r.core.alone(1), earlier.then_some("A task"), "{earlier}");
    }
}

/// While another message to the chat is still on its way, one that did not go
/// in gives nothing back.
#[tokio::test]
async fn a_chat_is_not_given_back_while_another_message_is_on_its_way() {
    let mut r = away();
    let other = refused_here(&mut r, false, false);
    let flight = refused_here(&mut r, false, true);
    r.core.auto.flights.push(other);
    r.core
        .answered(flight, Err(EngineError::Refused("no".into())));
    assert_eq!(r.core.alone(1), Some("A task"));
    assert!(r.core.auto.store.data.unconfirmed.contains("chat1"));
}

/// A tab that is gone holds nothing for the chat, not even the state it was in
/// last: no message goes, for want of a tab.
#[tokio::test]
async fn a_tab_that_is_gone_does_not_count_as_busy() {
    let mut r = away();
    let tab = r.core.tabs.get_mut(&1).unwrap();
    tab.present = false;
    tab.state = AdapterState::Busy;
    let why = r.core.free_tab(None, "chat1", r.core.wall()).unwrap_err();
    assert!(!why.contains("still writing"), "{why}");
}

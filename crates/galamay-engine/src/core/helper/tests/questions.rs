//! A question from one chat to another (section 13): who may ask whom, what
//! is sent, and every way it ends.

use std::time::Duration;

use galamay_protocol::access::AccessLevel;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::super::*;
use crate::core::tests::rig::Rig;

type Said = oneshot::Receiver<Result<String, String>>;

/// Tab 1 shows `chat1`, which may ask; tab 2 shows `chat2`, which takes
/// work.
fn two() -> Rig {
    let mut r = Rig::ready();
    r.chat_ready(2, "chat2");
    switch(&mut r, "chat1", false, true).unwrap();
    switch(&mut r, "chat2", true, true).unwrap();
    r.sent();
    r
}

fn switch(r: &mut Rig, chat: &str, takes: bool, on: bool) -> Result<(), EngineError> {
    r.core.set_chat_switch(chat.into(), takes, on)
}

fn ask(r: &mut Rig, task: &str, text: &str) -> Said {
    let (reply, answer) = oneshot::channel();
    r.core.on_chat_call(ChatCall::Ask {
        task: task.into(),
        chat: "chat1".into(),
        to: "chat-2".into(),
        text: text.into(),
        reply,
    });
    answer
}

/// A task in `chat1` asked, and the question is being typed into `chat2`.
fn asked(r: &mut Rig) -> (String, Said, Value) {
    let task = r.core.new_task(1).unwrap();
    let answer = ask(r, &task, "What is in the folder?");
    let say = r.sent_of("say").pop().expect("no question went out");
    (task, answer, say)
}

fn page(r: &mut Rig, say: &Value, error: Option<&str>) {
    let mut m = json!({"type": "delivery", "re": say["id"], "ok": error.is_none()});
    if let Some(e) = error {
        m["error"] = json!(e);
    }
    r.frame(m);
    // The tick reads the page's answer, then looks at what still waits.
    r.core.automatic_tick();
}

fn list(r: &mut Rig, asker: &str) -> Result<String, String> {
    let (reply, mut answer) = oneshot::channel();
    r.core.on_chat_call(ChatCall::List {
        chat: asker.into(),
        reply,
    });
    answer.try_recv().unwrap()
}

fn answer_of(r: &mut Rig, id: &str, wait: Option<u64>) -> oneshot::Receiver<Result<Told, String>> {
    let (reply, answer) = oneshot::channel();
    r.core.on_chat_call(ChatCall::Answer {
        task: "t".into(),
        chat: "chat1".into(),
        id: id.into(),
        wait_secs: wait,
        reply,
    });
    answer
}

fn words(rx: &mut oneshot::Receiver<Result<Told, String>>) -> String {
    match rx.try_recv().unwrap() {
        Ok(told) => told.body,
        Err(why) => why,
    }
}

fn refusal(rx: &mut Said) -> String {
    rx.try_recv().unwrap().unwrap_err()
}

#[test]
fn a_page_without_a_chat_id_is_told_from_one_with_it() {
    assert!(from_id("c1-ab_2-cd"));
    for made_up in ["chat1", "c1_2-3", "c1-2_3", "c-2_3-4", "cA-2_3-4"] {
        assert!(!from_id(made_up), "{made_up}");
    }
}

#[tokio::test]
async fn a_switch_is_for_a_chat_that_is_there_and_keeps_its_name() {
    let mut r = two();
    for chat in ["", "nowhere", "program:x"] {
        assert!(switch(&mut r, chat, true, true).is_err(), "{chat:?}");
    }
    switch(&mut r, "chat1", true, true).unwrap();
    let name = r.core.chat_short_name("chat1").unwrap();
    switch(&mut r, "chat1", true, false).unwrap();
    assert_eq!(
        r.core.chat_short_name("chat1"),
        Some(name),
        "it may still ask"
    );
    switch(&mut r, "chat1", false, false).unwrap();
    assert_eq!(r.core.chat_short_name("chat1"), None);
    // A connected program is never one that hands out work.
    assert!(!r.core.may_hand_out_work(-1));
}

#[tokio::test]
async fn only_a_chat_the_user_let_may_ask_and_only_one_that_takes_work() {
    let mut r = two();
    let program = format!("{PROGRAM_CHAT}1");
    let why = r.core.may_ask_chat(&program, "chat-2", None).unwrap_err();
    assert!(why.contains("connected program"), "{why}");
    assert!(list(&mut r, &program).is_err());
    assert!(
        list(&mut r, "chat2")
            .unwrap_err()
            .contains("has not let this chat")
    );
    // A program's chat that somehow got into the list is not asked.
    r.core.auto.store.data.takes.insert(program.clone());
    r.core.auto.store.data.names.insert(program.clone(), 9);
    let why = r.core.may_ask_chat("chat1", "chat-9", None).unwrap_err();
    assert!(why.contains("cannot be asked"), "{why}");
}

#[tokio::test]
async fn the_list_names_each_chat_and_says_whether_it_is_free() {
    let mut r = two();
    r.frame(
        json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2",
        "state": "ready", "provider_name": "ChatGPT", "title": "Plans"}),
    );
    // One that is in the list without a name is left out.
    r.chat_ready(3, "chat3");
    r.core.auto.store.data.takes.insert("chat3".into());
    let text = list(&mut r, "chat1").unwrap();
    assert!(
        text.contains("chat-2, a chat on ChatGPT titled \"Plans\": free"),
        "{text}"
    );
    assert_eq!(text.lines().count(), 2, "{text}");
    // A task works there, or a question is on its way: busy.
    r.core.new_task(2).unwrap();
    assert!(list(&mut r, "chat1").unwrap().ends_with(": busy"));
    r.frame(json!({"type": "chat_closed", "tab": 2}));
    assert_eq!(
        list(&mut r, "chat1").unwrap(),
        "No other chat that takes work is open."
    );
    // Gone from the tabs, the chat is still described by what was kept.
    assert!(r.core.describe_chat("chat2").starts_with("chat-2"));
}

#[tokio::test]
async fn a_title_or_a_site_that_is_not_there_is_left_out() {
    let mut r = two();
    r.core.tabs.get_mut(&2).unwrap().site = None;
    r.core.tabs.get_mut(&2).unwrap().title = Some("  ".into());
    assert_eq!(r.core.describe_chat("chat2"), "chat-2");
    // With masking off the title and the question are as they are.
    r.core.safety.mask_secrets = false;
    assert_eq!(r.core.question_text("a\r\nb"), "a\nb");
}

#[tokio::test]
async fn a_question_is_refused_when_it_cannot_be_asked() {
    let mut r = two();
    let mut answer = ask(&mut r, "t-none", "x");
    assert!(refusal(&mut answer).contains("the task ended"));
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, &"x".repeat(MAX_SAY_CHARS));
    assert!(refusal(&mut answer).contains("too long"));
    let name = r.core.auto.store.data.names.remove("chat1").unwrap();
    let mut answer = ask(&mut r, &task, "x");
    assert!(refusal(&mut answer).contains("this chat has no name"));
    r.core.auto.store.data.names.insert("chat1".into(), name);
    switch(&mut r, "chat2", true, false).unwrap();
    r.core.auto.store.data.names.insert("chat2".into(), 2);
    let mut answer = ask(&mut r, &task, "x");
    assert!(refusal(&mut answer).starts_with("Nothing was sent: "));
    assert!(r.core.helpers.questions.is_empty());
    assert_eq!(r.sent_of("say"), Vec::<Value>::new());
}

#[tokio::test]
async fn an_approval_shows_the_question_or_blocks_the_call() {
    let mut r = two();
    r.grant();
    let call = Call {
        id: galamay_protocol::CallId::new("q").unwrap(),
        tool: "chat.ask".into(),
        args: json!({"to": "chat-2", "text": "Hi"})
            .as_object()
            .unwrap()
            .clone(),
    };
    // A plan of another kind, without a place to show what is sent.
    let mut planned = r
        .core
        .node
        .plan(
            "t-x",
            &[Request::new("q", "fs.list", json!({"path": r.at("")}))],
        )
        .unwrap()
        .remove(0);
    r.core.show_question(1, &mut planned, &call);
    assert_eq!(planned.verdict, Verdict::Blocked);
    assert!(
        planned.reason.contains("could not be shown"),
        "{}",
        planned.reason
    );

    planned.verdict = Verdict::NeedsApproval;
    planned.external = Some(galamay_protocol::wire::ExternalPreview {
        server: "galamay".into(),
        tool: "chat.ask".into(),
        arguments: String::new(),
        complete: true,
        read_only: false,
        destructive: false,
    });
    let mut long = call.clone();
    long.args.insert(
        "text".into(),
        json!("x".repeat(MAX_EXTERNAL_ARGUMENTS_CHARS)),
    );
    r.core.show_question(1, &mut planned, &long);
    assert_eq!(planned.verdict, Verdict::Blocked);
    assert!(
        planned.reason.contains("too long to show"),
        "{}",
        planned.reason
    );
}

#[tokio::test]
async fn a_question_whose_asker_stopped_is_not_typed() {
    let mut r = two();
    // The other chat is busy, so the question waits.
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, "x");
    assert!(answer.try_recv().is_err(), "waiting");
    r.core.tasks.get_mut(&task).unwrap().state = TaskState::Paused;
    r.core.helper_tick();
    assert!(refusal(&mut answer).contains("the task that asked ended"));
}

#[tokio::test]
async fn a_question_that_may_no_longer_be_asked_is_not_typed() {
    let mut r = two();
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, "x");
    r.core.auto.store.data.may_ask.clear();
    r.core.helper_tick();
    assert!(refusal(&mut answer).starts_with("Nothing was sent: "));
    assert_eq!(r.sent_of("say"), Vec::<Value>::new());
}

#[tokio::test]
async fn a_question_that_cannot_lower_the_other_chat_is_not_typed() {
    let mut r = two();
    // The file of chat levels cannot be written.
    let file = r.data.path().join(crate::chatctl::CHAT_ACCESS_FILE);
    r.core
        .chats
        .set_level("chat1", None, AccessLevel::ReadWrite)
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, "x");
    assert!(refusal(&mut answer).starts_with("Nothing was sent: "));
    assert_eq!(r.sent_of("say"), Vec::<Value>::new());
    assert!(r.core.chats.lent_to("chat2").is_none());
}

#[tokio::test]
async fn a_question_without_a_record_is_not_typed_and_lowers_nothing() {
    let mut r = two();
    let file = r.data.path().join(crate::unattended::UNATTENDED_FILE);
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    let task = r.core.new_task(1).unwrap();
    let _answer = ask(&mut r, &task, "x");
    assert_eq!(r.sent_of("say"), Vec::<Value>::new());
    assert!(r.core.chats.lent_to("chat2").is_none());
    assert!(!r.core.helpers.busy_for_another("chat2"));
}

/// The question waits for the other chat's answer as long as the AI says.
#[tokio::test]
async fn an_answer_is_waited_for_and_given_once_it_is_there() {
    let mut r = two();
    let (_, mut answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    assert!(answer.try_recv().unwrap().unwrap().contains("q1"));
    assert!(words(&mut answer_of(&mut r, "q9", None)).contains("There is no question q9"));
    assert!(words(&mut answer_of(&mut r, "q1", Some(0))).contains("has not answered"));
    let mut waits = answer_of(&mut r, "q1", Some(30));
    assert!(waits.try_recv().is_err());
    r.clock.advance(Duration::from_secs(30));
    r.core.helper_tick();
    assert!(words(&mut waits).contains("has not answered"));

    // A question that is gone while waited for is said to be gone.
    let mut waits = answer_of(&mut r, "q1", None);
    r.core.helpers.questions.clear();
    r.core.wake(|_| true);
    assert_eq!(words(&mut waits), "That question is gone.");
}

/// What the page says after the question ended: nobody waits for an answer
/// that cannot come.
#[tokio::test]
async fn a_question_that_ended_while_it_was_typed_says_so() {
    let mut r = two();
    let (task, mut answer, say) = asked(&mut r);
    r.core.question_task_over(&task, "was stopped");
    assert!(answer.try_recv().is_err(), "the page has not said yet");
    page(&mut r, &say, None);
    let said = refusal(&mut answer);
    assert!(
        said.contains("was typed into chat-2, but it ended"),
        "{said}"
    );
    // Heard of a second time, or of a question that is gone: nothing more.
    r.core
        .question_typed("q1", "chat2", None, false, false, None);
    r.core
        .question_typed("q9", "chat2", None, false, false, None);
    r.core.question_task_over("t-none", "was stopped");
}

#[tokio::test]
async fn a_question_the_page_did_not_take_leaves_the_chat_as_it_was() {
    for (error, words) in [
        ("composer_not_found", "Nothing was sent: "),
        (PAGE_LEFT_DURING_SEND, "was not confirmed"),
    ] {
        let mut r = two();
        let (_, mut answer, say) = asked(&mut r);
        assert!(r.core.chats.lent_to("chat2").is_some());
        page(&mut r, &say, Some(error));
        let said = refusal(&mut answer);
        assert!(said.contains(words), "{error}: {said}");
        // Where it is not known whether the text went in, the chat stays low.
        assert_eq!(
            r.core.chats.lent_to("chat2").is_some(),
            error == PAGE_LEFT_DURING_SEND
        );
    }
}

/// The user writes before the page has answered: the chat is theirs again,
/// and the answer of the page changes nothing about it.
#[tokio::test]
async fn an_untyped_question_after_the_chat_was_given_back_takes_nothing_back() {
    let mut r = two();
    let (_, mut answer, say) = asked(&mut r);
    r.core.chats.give_back("chat2");
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    r.sent();
    page(&mut r, &say, Some(CHAT_BUSY));
    assert!(r.core.chats.lent_to("chat2").is_none());
    assert_eq!(r.sent_of("instructions"), Vec::<Value>::new());
    // It waits for the chat to be free again.
    assert!(answer.try_recv().is_err());
}

/// What the AI in the asked chat had waiting when the user wrote is dropped.
#[tokio::test]
async fn the_users_word_drops_calls_that_waited_in_the_asked_chat() {
    let mut r = two();
    let (_, _answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    let other = r.core.new_task(2).unwrap();
    r.core.tasks.get_mut(&other).unwrap().queued = Some(Vec::new());
    r.core.question_interrupted(2, true, false);
    let t = &r.core.tasks[&other];
    assert!(t.queued.is_none());
    assert!(t.notes[0].contains("was dropped"));
    // Without word that the text is in, the chat is not given back yet.
    assert!(r.core.chats.lent_to("chat2").is_some());
}

#[tokio::test]
async fn a_renamed_chat_stays_low_even_when_that_cannot_be_written() {
    let mut r = two();
    let (_, _answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    r.emitted();
    // A name the file of chat levels does not take.
    r.core.tabs.get_mut(&2).unwrap().chat = String::new();
    r.core.question_chat_changed(2, "chat2", Some(true));
    assert!(r.warnings()[0].contains("only until Galamay is closed"));
}

/// Twenty questions that are over are kept for their asker; older ones go.
#[tokio::test]
async fn old_questions_are_forgotten() {
    let mut r = two();
    let (_, _answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    r.core.question_reply(2, "Done.", true);
    for n in 2..=(KEPT_MAX + 2) {
        r.core.helpers.questions.push(Question {
            id: format!("q{n}"),
            task: "t".into(),
            asker: "chat1".into(),
            asker_label: ChatLabel::default(),
            from: "chat-1".into(),
            to: "chat2".into(),
            name: "chat-2".into(),
            text: String::new(),
            ceiling: r.core.chats.ceiling_of("chat1"),
            reply: None,
            state: State::Ended("over".into()),
            at: r.core.now(),
            wall: r.core.wall(),
        });
    }
    r.core.helper_tick();
    assert_eq!(r.core.helpers.questions.len(), KEPT_MAX);
    assert_eq!(r.core.helpers.questions[0].id, "q3");
    // A reply with no question open there is just a reply.
    r.core.question_reply(2, "More.", true);
}

/// The approval of a call of an asked chat names who asked, as far as it is
/// still known.
#[tokio::test]
async fn who_asked_is_named_with_what_is_known_of_them() {
    let mut r = two();
    let (_, _answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    for (title, site, want) in [
        (Some("T"), Some("S"), "chat-1 (S, \"T\")"),
        (None, Some("S"), "chat-1 (S)"),
        (Some("T"), None, "chat-1 (\"T\")"),
        (None, None, "chat-1"),
    ] {
        let label = &mut r.core.helpers.questions[0].asker_label;
        label.title = title.map(Into::into);
        label.site_name = site.map(Into::into);
        assert_eq!(r.core.asked_by(2).as_deref(), Some(want));
    }
    // Forgotten after a restart: the short name alone.
    r.core.helpers.questions.clear();
    assert_eq!(r.core.asked_by(2).as_deref(), Some("chat-1"));
}

/// A chat that leaves the app's list takes its switches and open questions.
#[tokio::test]
async fn a_chat_that_left_the_list_takes_its_questions_along() {
    let mut r = two();
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, "x");
    r.frame(json!({"type": "chat_closed", "tab": 2}));
    r.core.helper_tick();
    assert!(refusal(&mut answer).contains("left the app's list"));
    assert!(r.core.auto.store.data.takes.is_empty());
}

/// A chat with settings of its own takes a switch without a tab, and keeps
/// its name while it still takes work.
#[tokio::test]
async fn a_chat_without_a_tab_takes_a_switch_and_keeps_its_name_for_the_other() {
    let mut r = two();
    r.core
        .chats
        .set_level("chat2", None, AccessLevel::Full)
        .unwrap();
    r.frame(json!({"type": "chat_closed", "tab": 2}));
    switch(&mut r, "chat2", false, true).unwrap();
    let name = r.core.chat_short_name("chat2");
    switch(&mut r, "chat2", false, false).unwrap();
    assert!(name.is_some());
    assert_eq!(r.core.chat_short_name("chat2"), name, "it takes work");
}

/// A chat that takes work itself is not in its own list, and a chat that was
/// asked a question is busy though it could be typed into.
#[tokio::test]
async fn the_list_leaves_out_the_asking_chat_and_calls_an_asked_chat_busy() {
    let mut r = two();
    switch(&mut r, "chat1", true, true).unwrap();
    let text = list(&mut r, "chat1").unwrap();
    assert!(
        text.lines().skip(1).all(|l| l.starts_with("chat-2")),
        "{text}"
    );
    let (_, mut answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    assert!(answer.try_recv().unwrap().is_ok());
    r.clock.advance(Duration::from_secs(61));
    assert!(list(&mut r, "chat1").unwrap().ends_with(": busy"));
}

/// The reply in the asked chat may come before the page has said that the
/// question was typed: the asking AI is told it was asked all the same.
#[tokio::test]
async fn an_answer_that_overtakes_the_delivery_is_kept() {
    let mut r = two();
    let (_, mut answer, say) = asked(&mut r);
    r.core.question_heard(2);
    r.core.question_reply(2, "Two files.", true);
    page(&mut r, &say, None);
    assert!(answer.try_recv().unwrap().unwrap().contains("q1"));
    assert!(words(&mut answer_of(&mut r, "q1", None)).contains("Two files."));
}

/// Only the chat that was asked and the tab the question went into end it.
#[tokio::test]
async fn other_chats_and_tabs_leave_a_question_as_it_is() {
    let mut r = two();
    r.chat_ready(3, "chat3");
    let (_, mut answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    assert!(answer.try_recv().unwrap().is_ok());
    // A reply, a closed tab, a changed chat and an ended task elsewhere.
    r.core.question_reply(3, "Not an answer.", true);
    r.core.question_tab_gone(3);
    r.core.question_chat_changed(3, "chat3", None);
    let other = r.core.new_task(3).unwrap();
    r.core.question_task_over(&other, "was stopped");
    assert!(r.core.helpers.busy_for_another("chat2"));
    assert!(words(&mut answer_of(&mut r, "q1", Some(0))).contains("has not answered"));
}

#[tokio::test]
async fn a_waiting_question_outlives_another_task() {
    let mut r = two();
    r.chat_ready(3, "chat3");
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, "x");
    let other = r.core.new_task(3).unwrap();
    r.core.question_task_over(&other, "was stopped");
    assert!(answer.try_recv().is_err(), "it still waits");
}

/// The chat that asked leaves the app's list: its question ends.
#[tokio::test]
async fn a_question_ends_when_the_asking_chat_left_the_list() {
    let mut r = two();
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    let task = r.core.new_task(1).unwrap();
    let mut answer = ask(&mut r, &task, "x");
    r.core.tabs.remove(&1);
    r.core.helper_tick();
    assert!(refusal(&mut answer).contains("left the app's list"));
}

fn ended_question(r: &Rig, n: usize, to: &str) -> Question {
    Question {
        id: format!("q{n}"),
        task: "t".into(),
        asker: "chat1".into(),
        asker_label: ChatLabel::default(),
        from: "chat-1".into(),
        to: to.into(),
        name: "chat-2".into(),
        text: String::new(),
        ceiling: r.core.chats.ceiling_of("chat1"),
        reply: None,
        state: State::Ended("over".into()),
        at: r.core.now(),
        wall: r.core.wall(),
    }
}

/// A question that is still being typed keeps its place until the page has
/// said what became of it, however many ended after it.
#[tokio::test]
async fn a_question_still_to_be_answered_is_not_forgotten() {
    let mut r = two();
    let (task, mut answer, say) = asked(&mut r);
    r.core.question_task_over(&task, "was stopped");
    for n in 2..=(KEPT_MAX + 2) {
        let q = ended_question(&r, n, "chat3");
        r.core.helpers.questions.push(q);
    }
    // The newest of another chat does not name who asked this one.
    r.core.helpers.questions[0].asker_label.title = Some("Mine".into());
    let who = r.core.asked_by(2).unwrap();
    assert!(who.contains("\"Mine\""), "{who}");
    r.core.helper_tick();
    assert_eq!(r.core.helpers.questions[0].id, "q1");
    page(&mut r, &say, None);
    assert!(refusal(&mut answer).contains("but it ended"));
}

/// A chat that already has a question on its way is listed as busy.
#[tokio::test]
async fn a_chat_that_was_just_asked_is_listed_as_busy() {
    let mut r = two();
    let (_task, _answer, _say) = asked(&mut r);
    let listed = list(&mut r, "chat1").unwrap();
    assert!(listed.ends_with("busy"), "{listed}");
}

/// The chat was asked a question, and the record of who works alone is gone
/// (a damaged file after a restart): what it does next is still judged as led
/// by outside text.
#[tokio::test]
async fn a_chat_that_was_asked_stays_tainted_without_the_record_of_it() {
    let mut r = two();
    let (_task, _answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    r.core.auto.store.data.alone.clear();
    r.grant();
    r.core
        .set_mode(ApprovalMode::Auto, ModeSource::App, None)
        .unwrap();
    std::fs::write(r.root.path().join("old.txt"), "x\n").unwrap();
    let path = crate::core::tests::rig::fwd(r.root.path());
    let delete = json!([{"id": "d1", "tool": "fs.delete",
        "args": {"path": format!("{path}/old.txt")}}]);
    let block = format!("```galamay\n{}\n```", json!({ "calls": delete }));
    r.frame(
        json!({"type": "assistant_done", "tab": 2, "chat": "chat2", "turn": 9,
        "text": block, "complete": true}),
    );
    let approval = loop {
        let job = r.next_job().await;
        r.core.on_job(job);
        if let Some(a) = r.sent_of("approval").pop() {
            break a;
        }
    };
    assert_eq!(approval["calls"][0]["call_id"], "d1");
    assert!(r.root.path().join("old.txt").exists());
}

/// A question that waits for its turn keeps the chat listed as busy, though
/// the page is free again.
#[tokio::test]
async fn a_chat_with_a_question_still_waiting_is_listed_as_busy() {
    let mut r = two();
    r.frame(
        json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2",
        "state": "busy"}),
    );
    let task = r.core.new_task(1).unwrap();
    let _answer = ask(&mut r, &task, "x");
    r.frame(
        json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2",
        "state": "ready"}),
    );
    let listed = list(&mut r, "chat1").unwrap();
    assert!(listed.ends_with("busy"), "{listed}");
}

/// The state of the first question and whether its asker is still waited
/// for.
fn first(r: &Rig) -> (bool, bool, bool) {
    let q = &r.core.helpers.questions[0];
    (
        matches!(q.state, State::Waiting),
        matches!(q.state, State::Ended(_)),
        q.reply.is_some(),
    )
}

/// A question that waits because the other chat is busy.
fn waiting() -> (Rig, String, Said) {
    let mut r = two();
    r.frame(json!({"type": "chat_ready", "tab": 2, "provider": "chatgpt", "chat": "chat2", "state": "busy"}));
    let task = r.core.new_task(1).unwrap();
    let answer = ask(&mut r, &task, "x");
    r.sent();
    assert_eq!(first(&r), (true, false, true));
    (r, task, answer)
}

#[tokio::test]
async fn a_question_that_is_not_there_types_nothing() {
    let (mut r, _task, mut answer) = waiting();
    r.core.send_question("q99");
    r.core
        .question_typed("q99", "chat2", None, false, false, None);
    r.core.end_question("q99", "gone");
    assert!(r.sent().is_empty());
    assert!(answer.try_recv().is_err(), "the question waits on");
}

/// A task that ended or was paused asks nothing any more, however the
/// question learns of it.
#[tokio::test]
async fn a_waiting_question_of_a_task_that_no_longer_runs_is_not_typed() {
    for state in [TaskState::Done, TaskState::Paused] {
        let (mut r, task, mut answer) = waiting();
        r.core.tasks.get_mut(&task).unwrap().state = state;
        r.chat_ready(2, "chat2");
        r.core.send_question("q1");
        assert!(refusal(&mut answer).contains("the task that asked ended"));
        assert!(r.sent_of("say").is_empty());
    }
}

/// The page's answer is taken once: a second one tells nobody anything and
/// does not open the question again.
#[tokio::test]
async fn a_second_answer_of_the_page_changes_nothing() {
    for (failed, busy, untyped) in [
        (None, false, false),
        (Some("broke".to_owned()), false, true),
        (Some("broke".to_owned()), true, false),
    ] {
        let mut r = two();
        let (_task, mut answer, _say) = asked(&mut r);
        r.core
            .question_typed("q1", "chat2", None, untyped, busy, failed.clone());
        answer.try_recv().unwrap().ok();
        let before = first(&r);
        r.core
            .question_typed("q1", "chat2", None, untyped, busy, failed);
        assert_eq!(first(&r), before, "{busy} {untyped}");
    }
}

/// Only a question that is being typed goes back to waiting: one that ended
/// meanwhile stays ended.
#[tokio::test]
async fn a_busy_answer_for_an_ended_question_does_not_reopen_it() {
    let mut r = two();
    let (task, mut answer, _say) = asked(&mut r);
    r.core.question_task_over(&task, "was stopped");
    r.core.question_typed(
        "q1",
        "chat2",
        None,
        true,
        true,
        Some("the chat was busy".into()),
    );
    assert!(refusal(&mut answer).contains("Nothing was sent"));
    assert_eq!(first(&r), (false, true, false));
}

#[tokio::test]
async fn a_waiting_question_nobody_waits_for_ends_quietly() {
    let (mut r, _task, mut answer) = waiting();
    r.core.helpers.questions[0].reply = None;
    r.core.end_question("q1", "over");
    assert_eq!(first(&r), (false, true, false));
    assert!(answer.try_recv().is_err(), "nothing is said to anybody");
}

/// A tab that names a task the engine does not have is passed over when what
/// waited to run is dropped.
#[tokio::test]
async fn a_tab_with_a_forgotten_task_is_passed_over_when_the_user_writes() {
    let mut r = two();
    let (_task, _answer, say) = asked(&mut r);
    page(&mut r, &say, None);
    r.core.tabs.get_mut(&2).unwrap().open_task = Some("gone".into());
    r.core.question_interrupted(2, true, true);
    assert!(
        r.core.chats.lent_to("chat2").is_none(),
        "the chat is theirs"
    );
}

/// What the approval shows must be the whole of what goes: characters that
/// are written out can make it too long to show.
#[tokio::test]
async fn a_question_too_long_to_show_is_blocked() {
    let r = two();
    let mut call = galamay_protocol::parse::Call {
        id: galamay_protocol::CallId::new("c1").unwrap(),
        tool: "chat.ask".into(),
        args: serde_json::Map::new(),
    };
    call.args.insert("to".into(), "chat-2".into());
    call.args
        .insert("text".into(), "\u{200b}".repeat(3_000).into());
    let mut plan = crate::core::tests::plan(&[]);
    plan.verdict = Verdict::NeedsApproval;
    plan.external = Some(galamay_protocol::wire::ExternalPreview {
        server: "galamay".into(),
        tool: "chat.ask".into(),
        arguments: String::new(),
        complete: false,
        read_only: false,
        destructive: false,
    });
    r.core.show_question(1, &mut plan, &call);
    assert_eq!(plan.verdict, Verdict::Blocked);
    assert!(plan.reason.contains("too long to show"), "{}", plan.reason);
    assert_eq!(plan.external.unwrap().arguments, "", "nothing half shown");
}

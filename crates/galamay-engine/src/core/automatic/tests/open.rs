//! The mark a control client's message leaves on its chat.

use tokio::sync::oneshot;

use super::super::*;
use crate::core::tests::rig::Rig;
use crate::unattended::UNATTENDED_FILE;

const WORDS: &str = "Delete the old files.";

fn waited(r: &Rig) -> bool {
    r.core.auto.store.data.unconfirmed.contains("chat1")
}

fn marked(r: &Rig) -> bool {
    r.core.auto.store.data.alone.contains_key("chat1")
}

#[tokio::test]
async fn the_echo_of_what_was_typed_waits_for_nothing_more() {
    let mut r = Rig::ready();
    r.core.typed_for_another(1, WORDS).unwrap();
    assert!(marked(&r) && waited(&r));
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r) && !waited(&r));
    // The user's own words then free the chat.
    r.core.heard_user_message(1, "Go on.", false);
    assert!(!marked(&r));
    // The same echo once more, with nothing waited for.
    r.core.typed_for_another(1, WORDS).unwrap();
    r.core.auto.store.data.unconfirmed.clear();
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r));
}

#[tokio::test]
async fn a_message_the_page_did_not_type_leaves_the_chat_as_it_was() {
    for before in [None, Some("Morning check")] {
        let mut r = Rig::ready();
        if let Some(goal) = before {
            let alone = &mut r.core.auto.store.data.alone;
            alone.insert("chat1".into(), goal.into());
        }
        let typed = r.core.typed_for_another(1, WORDS).unwrap();
        // It may still go in, or has: the echo is waited for.
        r.core.answered_for_another(&typed, None);
        r.core.answered_for_another(&typed, Some("not_sent"));
        assert!(marked(&r) && waited(&r));
        r.core
            .answered_for_another(&typed, Some("composer_not_found"));
        assert_eq!(r.core.alone(1), before);
        assert!(!waited(&r) && r.core.auto.others.is_empty());
        // The same words are then the user's own.
        r.core.heard_user_message(1, WORDS, false);
        assert!(!marked(&r));
        // Said once more, there is nothing left to put back.
        r.core.not_typed_for_another(&typed);
        assert!(!marked(&r));
    }
}

/// What stood in the message box may be sent by hand: the chat stays marked
/// and the echo known, but the user's own words count at once.
#[tokio::test]
async fn a_message_typed_and_not_sent_keeps_its_mark() {
    let mut r = Rig::ready();
    let typed = r.core.typed_for_another(1, WORDS).unwrap();
    r.core.answered_for_another(&typed, Some("chat_changed"));
    assert!(marked(&r) && !waited(&r));
    r.core.heard_user_message(1, WORDS, false);
    assert!(marked(&r));
    r.core.heard_user_message(1, "Go on.", false);
    assert!(!marked(&r));
}

/// Of two messages the first may fail after the second went in: the second
/// decides, and it is waited for.
#[tokio::test]
async fn a_message_that_failed_does_not_free_a_chat_with_a_later_one() {
    let mut r = Rig::ready();
    let send = |r: &mut Rig, words: &str| {
        let (reply, answer) = oneshot::channel();
        let who = BY_CONTROL;
        let id = r.core.start_say(1, words.into(), None, who, false, reply);
        (id.unwrap(), answer)
    };
    let (first, _one) = send(&mut r, "Run the tests.");
    let (second, _two) = send(&mut r, WORDS);
    let failed = |r: &mut Rig, id: String| {
        let re = MessageId::new(id).unwrap();
        r.core.on_delivery(&re, false, Some("chat_busy".into()));
    };
    failed(&mut r, first);
    assert!(marked(&r) && waited(&r));
    failed(&mut r, second);
    // It took the mark over from the first, so the chat keeps it.
    assert!(marked(&r) && !waited(&r));
}

/// The same words of the user in another chat are not that echo.
#[tokio::test]
async fn an_echo_is_known_only_where_it_was_typed() {
    let mut r = Rig::ready();
    r.core.typed_for_another(1, WORDS).unwrap();
    r.core.auto.others[0].chat = "another".into();
    r.core.auto.others[0].tab = 7;
    r.core.auto.store.data.unconfirmed.clear();
    r.core.heard_user_message(1, WORDS, false);
    assert!(!marked(&r));
    assert_eq!(r.core.auto.others.len(), 1);
}

/// While a message of Galamay's own is on its way into the chat, that one
/// is still waited for, whatever becomes of the control client's.
#[tokio::test]
async fn a_message_of_galamays_own_on_its_way_is_still_waited_for() {
    let mut r = Rig::ready();
    let (reply, mut answer) = oneshot::channel();
    let draft = ScheduleDraft {
        id: None,
        name: "Check".into(),
        text: Some("Run the tests.".into()),
        prompt: None,
        site: "chatgpt".into(),
        chat: "chat1".into(),
        when: When::Hours { hours: 1 },
    };
    r.core.on_auto(Request::Save { draft, reply });
    let id = answer.try_recv().unwrap().unwrap();
    let (reply, _sent) = oneshot::channel();
    r.core.on_auto(Request::RunNow { id, reply });
    // Its echo comes, and the scheduled one is still to come.
    r.core.typed_for_another(1, WORDS).unwrap();
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r) && waited(&r) && r.core.auto.others.is_empty());
    let typed = r.core.typed_for_another(1, WORDS).unwrap();
    r.core
        .answered_for_another(&typed, Some("composer_not_found"));
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r) && waited(&r));
}

/// What marked the chat since stays when an earlier text was not typed.
#[tokio::test]
async fn a_later_mark_is_not_taken_back() {
    let mut r = Rig::ready();
    let typed = r.core.typed_for_another(1, WORDS).unwrap();
    let alone = &mut r.core.auto.store.data.alone;
    alone.insert("chat1".into(), "Morning check".into());
    r.core.not_typed_for_another(&typed);
    assert_eq!(r.core.alone(1), Some("Morning check"));
}

#[tokio::test]
async fn nothing_is_marked_when_the_mark_cannot_be_kept() {
    let mut r = Rig::ready();
    std::fs::create_dir(r.data.path().join(format!("{UNATTENDED_FILE}.tmp"))).unwrap();
    assert_eq!(r.core.typed_for_another(1, WORDS), None);
    assert!(!marked(&r) && !waited(&r));
    assert!(r.core.auto.others.is_empty());
}

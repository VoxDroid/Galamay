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
    assert!(r.core.typed_for_another(1, WORDS));
    assert!(marked(&r) && waited(&r));
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r) && !waited(&r));
    // The user's own words then free the chat.
    r.core.heard_user_message(1, "Go on.", false);
    assert!(!marked(&r));
    // The same echo once more, with nothing waited for.
    assert!(r.core.typed_for_another(1, WORDS));
    r.core.auto.store.data.unconfirmed.clear();
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r));
}

#[tokio::test]
async fn a_message_the_page_did_not_type_waits_for_nothing() {
    let mut r = Rig::ready();
    assert!(r.core.typed_for_another(1, WORDS));
    // It may still go in, or has: the echo is waited for.
    r.core.answered_for_another(1, None);
    r.core.answered_for_another(1, Some("not_sent"));
    assert!(waited(&r));
    r.core.answered_for_another(1, Some("composer_not_found"));
    assert!(marked(&r) && !waited(&r));
    r.core.heard_user_message(1, "Go on.", false);
    assert!(!marked(&r));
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
    assert!(r.core.typed_for_another(1, WORDS));
    r.core.answered_for_another(1, Some("composer_not_found"));
    assert!(!r.core.heard_user_message(1, WORDS, false));
    assert!(marked(&r) && waited(&r));
}

#[tokio::test]
async fn nothing_is_marked_when_the_mark_cannot_be_kept() {
    let mut r = Rig::ready();
    std::fs::create_dir(r.data.path().join(format!("{UNATTENDED_FILE}.tmp"))).unwrap();
    assert!(!r.core.typed_for_another(1, WORDS));
    assert!(!marked(&r) && !waited(&r));
    assert!(r.core.auto.others.is_empty());
}

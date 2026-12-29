//! The mark a control client's message leaves on its chat.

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
async fn nothing_is_marked_when_the_mark_cannot_be_kept() {
    let mut r = Rig::ready();
    std::fs::create_dir(r.data.path().join(format!("{UNATTENDED_FILE}.tmp"))).unwrap();
    assert!(!r.core.typed_for_another(1, WORDS));
    assert!(!marked(&r) && !waited(&r));
    assert!(r.core.auto.others.is_empty());
}

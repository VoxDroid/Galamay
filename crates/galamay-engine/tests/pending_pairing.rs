//! A right tag makes a pending pairing, not a stored one. Only a session
//! exchange on the same connection, with the new key, makes it the pairing;
//! until then the earlier pairing stays in force, and a pending key that is
//! not confirmed (connection gone, wrong proof, ten seconds, a restart) is
//! dropped and the code ends as `unfinished`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{EngineEvent, PAIRING_MAX_ATTEMPTS};
use galamay_protocol::auth::{self, Label, Party, Role};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::TryRecvError;

/// The pairing and pairing-end events in the order they came, waiting for
/// the next `pairing_closed` and then for quiet.
async fn ends(env: &mut Env) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        let e = env
            .event(|e| {
                matches!(
                    e,
                    EngineEvent::Paired { .. } | EngineEvent::PairingClosed { .. }
                )
            })
            .await;
        match e {
            EngineEvent::Paired { origin } => seen.push(format!("paired {origin}")),
            EngineEvent::PairingClosed { cause, .. } => {
                seen.push(format!("closed {cause:?}"));
                break;
            }
            _ => unreachable!(),
        }
    }
    tokio::time::sleep(QUIET).await;
    loop {
        match env.events.try_recv() {
            Ok(e @ (EngineEvent::Paired { .. } | EngineEvent::PairingClosed { .. })) => {
                panic!("{e:?} after {seen:?}")
            }
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
        }
    }
    seen
}

/// No pairing event has come since the last look.
fn none_yet(env: &mut Env) {
    loop {
        match env.events.try_recv() {
            Ok(e @ (EngineEvent::Paired { .. } | EngineEvent::PairingClosed { .. })) => {
                panic!("{e:?} before the session exchange")
            }
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
        }
    }
}

/// Pairs once and reads its events, so the test starts from a stored
/// pairing. Returns that key.
async fn paired_before(env: &mut Env) -> [u8; 32] {
    let k = env.pair().await;
    assert_eq!(
        ends(env).await,
        [format!("paired {ORIGIN}"), "closed Paired".into()]
    );
    k
}

async fn status(env: &Env) -> (Option<String>, bool) {
    let s = env.engine().status().await.unwrap();
    (s.paired_origin, s.pairing_open)
}

/// The key `k` opens a session on a new connection.
async fn works(env: &Env, k: &[u8; 32]) -> bool {
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    match c.hello(env.port(), k).await {
        Ok(_) => true,
        Err(ExchangeEnd::BadEngineProof) => false,
        Err(e) => panic!("hello: {e:?}"),
    }
}

/// The unfinished end, with the earlier pairing still the one in force.
async fn unfinished_keeps(env: &mut Env, old: &[u8; 32], new: &[u8; 32]) {
    assert_eq!(ends(env).await, ["closed Unfinished"]);
    assert_eq!(status(env).await, (Some(ORIGIN.to_owned()), false));
    assert!(works(env, old).await);
    assert!(!works(env, new).await);
}

/// The exchange up to the right tag, sent but its answer not read.
async fn confirm_unread(c: &mut Client, port: u16, code: &str) -> [u8; 32] {
    let (party, reply) = c.pair_to_reply(port, code).await.unwrap();
    let keys = party.finish(&raw32(&reply["share"])).unwrap();
    c.send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
        .await;
    keys.link_key
}

#[tokio::test]
async fn paired_is_reported_only_when_the_session_exchange_confirms_the_key() {
    let mut env = Env::new().await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let k = c.pair_exchange(port, &code).await.unwrap();
    // `paired` was read, but nothing is stored or reported yet; the code is
    // still listed, as it may still pair.
    tokio::time::sleep(QUIET).await;
    none_yet(&mut env);
    assert_eq!(status(&env).await, (None, true));
    c.hello(port, &k).await.unwrap();
    assert_eq!(
        ends(&mut env).await,
        [format!("paired {ORIGIN}"), "closed Paired".into()]
    );
    assert_eq!(status(&env).await, (Some(ORIGIN.to_owned()), false));
    // The session goes on on that connection, and the key works on others.
    c.sync().await;
    assert!(works(&env, &k).await);
    env.stop().await;
}

#[tokio::test]
async fn a_connection_closed_before_paired_is_read_keeps_the_old_pairing() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = confirm_unread(&mut c, port, &code).await;
    c.close().await;
    unfinished_keeps(&mut env, &old, &new).await;
    env.stop().await;
}

#[tokio::test]
async fn a_connection_closed_between_paired_and_hello_keeps_the_old_pairing() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    c.close().await;
    unfinished_keeps(&mut env, &old, &new).await;
    env.stop().await;
}

#[tokio::test]
async fn a_wrong_proof_in_the_confirming_hello_keeps_the_old_pairing() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    let ne = nonce();
    let id = c
        .send(json!({"type": "hello", "nonce": b64(&ne), "ext_version": "1"}))
        .await;
    let ch = c.answer_to(&id).await.unwrap();
    // The engine proves with the pending key on this connection.
    let ng = raw32(&ch["nonce"]);
    assert!(auth::verify(
        &new,
        Label::LinkEngine,
        port,
        &ne,
        &ng,
        &raw32(&ch["proof"])
    ));
    let id = c
        .send(json!({"type": "prove", "proof": b64(&[7; 32])}))
        .await;
    let e = c.answer_to(&id).await.unwrap();
    assert_eq!(e["code"], "unauthorized", "{e}");
    assert!(e.get("cause").is_none(), "{e}");
    assert_eq!(c.closed_with().await, Some(1008));
    unfinished_keeps(&mut env, &old, &new).await;
    env.stop().await;
}

#[tokio::test]
async fn the_old_pairing_serves_while_a_new_one_is_pending_and_after_it_failed() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    // While pending: the old key works on another connection, the new one
    // does not; the status still shows the old pairing.
    assert!(works(&env, &old).await);
    assert!(!works(&env, &new).await);
    assert_eq!(status(&env).await, (Some(ORIGIN.to_owned()), true));
    none_yet(&mut env);
    drop(c);
    unfinished_keeps(&mut env, &old, &new).await;
    // A full session on the old key, then a new pairing that does finish.
    env.token = Some(old);
    let mut s = env.session().await;
    s.sync().await;
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let newer = c.pair(port, &code).await.unwrap();
    assert_eq!(
        ends(&mut env).await,
        [format!("paired {ORIGIN}"), "closed Paired".into()]
    );
    assert!(works(&env, &newer).await);
    assert!(!works(&env, &old).await);
    env.stop().await;
}

#[tokio::test]
async fn a_pending_key_does_not_survive_a_restart() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    env.restart().await;
    assert_eq!(status(&env).await, (Some(ORIGIN.to_owned()), false));
    assert!(works(&env, &old).await);
    assert!(!works(&env, &new).await);
    env.stop().await;
}

#[tokio::test]
async fn a_pending_key_with_no_earlier_pairing_does_not_survive_a_restart() {
    let mut env = Env::new().await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    env.restart().await;
    assert_eq!(status(&env).await, (None, false));
    let mut d = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    assert_eq!(
        d.hello(env.port(), &new).await,
        Err(ExchangeEnd::Error("not_paired".into()))
    );
    env.stop().await;
}

#[tokio::test]
async fn a_pending_key_is_dropped_after_ten_seconds() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    env.advance(Duration::from_secs(9)).await;
    none_yet(&mut env);
    assert!(status(&env).await.1);
    env.advance(Duration::from_secs(2)).await;
    assert_eq!(c.closed_with().await, Some(1008));
    unfinished_keeps(&mut env, &old, &new).await;
    env.stop().await;
}

#[tokio::test]
async fn a_pending_pairing_that_runs_out_without_hello_is_closed_without_an_answer() {
    // The 10 seconds of the pending pairing and of the exchange both start
    // at `paired`, so they end together: the connection is closed, and no
    // `hello` can come after the drop to be answered.
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    env.advance(Duration::from_secs(11)).await;
    assert_eq!(c.closed_with().await, Some(1008));
    assert!(c.inbox.is_empty(), "{:?}", c.inbox);
    unfinished_keeps(&mut env, &old, &new).await;
    env.stop().await;
}

#[tokio::test]
async fn a_prove_after_the_pending_pairing_ran_out_is_told_unfinished() {
    // `hello` came in time, which gives the exchange 10 seconds more; the
    // pending pairing's own 10 seconds from `paired` do not grow, so a
    // `prove` after them is told how the code ended.
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    env.advance(Duration::from_secs(8)).await;
    let ne = nonce();
    let id = c
        .send(json!({"type": "hello", "nonce": b64(&ne), "ext_version": "1"}))
        .await;
    let ch = c.answer_to(&id).await.unwrap();
    assert_eq!(ch["type"], "challenge", "{ch}");
    let ng = raw32(&ch["nonce"]);
    env.advance(Duration::from_secs(3)).await;
    let proof = auth::proof(&new, Label::LinkExtension, port, &ne, &ng);
    let id = c.send(json!({"type": "prove", "proof": b64(&proof)})).await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "unfinished");
    assert_eq!(c.closed_with().await, Some(1008));
    unfinished_keeps(&mut env, &old, &new).await;
    env.stop().await;
}

#[tokio::test]
async fn a_pending_pairing_may_finish_after_the_code_would_have_expired() {
    // The right tag came at 115 seconds; the code's 120 seconds do not cut
    // off the session exchange that follows.
    let mut env = Env::new().await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    env.advance(Duration::from_secs(115)).await;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let k = c.pair_exchange(port, &code).await.unwrap();
    env.advance(Duration::from_secs(7)).await;
    none_yet(&mut env);
    c.hello(port, &k).await.unwrap();
    assert_eq!(
        ends(&mut env).await,
        [format!("paired {ORIGIN}"), "closed Paired".into()]
    );
    env.stop().await;
}

#[tokio::test]
async fn a_pending_pairing_cut_by_the_app_is_told_how_its_code_ended() {
    let mut env = Env::new().await;
    let old = paired_before(&mut env).await;
    let port = env.port();
    // Cancelled between `paired` and `hello`.
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    assert!(env.engine().cancel_pairing());
    assert_eq!(ends(&mut env).await, ["closed Cancelled"]);
    let id = c
        .send(json!({"type": "hello", "nonce": b64(&nonce()), "ext_version": "1"}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "cancelled");
    assert_eq!(c.closed_with().await, Some(1008));
    assert!(!works(&env, &new).await);
    // Replaced between `challenge` and `prove`: a right proof under the
    // new key no longer pairs.
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let new = c.pair_exchange(port, &code).await.unwrap();
    let ne = nonce();
    let id = c
        .send(json!({"type": "hello", "nonce": b64(&ne), "ext_version": "1"}))
        .await;
    let ch = c.answer_to(&id).await.unwrap();
    let ng = raw32(&ch["nonce"]);
    env.engine().start_pairing().unwrap();
    let proof = auth::proof(&new, Label::LinkExtension, port, &ne, &ng);
    let id = c.send(json!({"type": "prove", "proof": b64(&proof)})).await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "replaced");
    assert_eq!(c.closed_with().await, Some(1008));
    assert_eq!(ends(&mut env).await, ["closed Replaced"]);
    assert_eq!(status(&env).await, (Some(ORIGIN.to_owned()), true));
    assert!(works(&env, &old).await);
    assert!(!works(&env, &new).await);
    env.stop().await;
}

#[tokio::test]
async fn the_pending_key_is_confirmed_only_on_its_own_connection() {
    let mut env = Env::new().await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let k = c.pair_exchange(port, &code).await.unwrap();
    // Nothing is stored yet, so another connection is not paired at all.
    let mut d = Client::connect(port, Some(ORIGIN)).await.unwrap();
    assert_eq!(
        d.hello(port, &k).await,
        Err(ExchangeEnd::Error("not_paired".into()))
    );
    none_yet(&mut env);
    c.hello(port, &k).await.unwrap();
    assert_eq!(
        ends(&mut env).await,
        [format!("paired {ORIGIN}"), "closed Paired".into()]
    );
    env.stop().await;
}

/// The cause a `pairing_closed` answer carries.
fn cause_of(e: &Value) -> &str {
    assert_eq!(e["type"], "error", "{e}");
    assert_eq!(e["code"], "pairing_closed", "{e}");
    e["cause"].as_str().unwrap()
}

#[tokio::test]
async fn while_a_pairing_is_pending_the_code_takes_no_other_attempt() {
    let mut env = Env::new().await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let k = c.pair_exchange(port, &code).await.unwrap();
    let mut d = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let id = d
        .send(json!({"type": "pair", "nonce": b64(&nonce())}))
        .await;
    assert_eq!(cause_of(&d.answer_to(&id).await.unwrap()), "finishing");
    c.hello(port, &k).await.unwrap();
    assert_eq!(
        ends(&mut env).await,
        [format!("paired {ORIGIN}"), "closed Paired".into()]
    );
    env.stop().await;
}

#[tokio::test]
async fn a_right_tag_for_a_code_that_ended_is_told_how_it_ended() {
    let env = Env::new().await;
    let port = env.port();
    // Replaced.
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let (party, reply) = c.pair_to_reply(port, &code).await.unwrap();
    env.engine().start_pairing().unwrap();
    let keys = party.finish(&raw32(&reply["share"])).unwrap();
    let id = c
        .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "replaced");
    assert_eq!(c.closed_with().await, Some(1008));
    // Cancelled.
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let (party, reply) = c.pair_to_reply(port, &code).await.unwrap();
    env.engine().cancel_pairing();
    let keys = party.finish(&raw32(&reply["share"])).unwrap();
    let id = c
        .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "cancelled");
    // Expired: the share came at 115 seconds, the tag at 121.
    let code = env.engine().start_pairing().unwrap().code;
    env.clock.advance(Duration::from_secs(115));
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let (party, reply) = c.pair_to_reply(port, &code).await.unwrap();
    env.clock.advance(Duration::from_secs(6));
    let keys = party.finish(&raw32(&reply["share"])).unwrap();
    let id = c
        .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "expired");
    // Nothing was paired.
    assert_eq!(status(&env).await, (None, false));
    env.stop().await;
}

/// `pair` alone: the two nonces of an exchange whose share is not sent yet.
async fn pair_only(c: &mut Client) -> ([u8; 32], [u8; 32]) {
    let ne = nonce();
    let id = c.send(json!({"type": "pair", "nonce": b64(&ne)})).await;
    let ch = c.answer_to(&id).await.unwrap();
    assert_eq!(ch["type"], "pair_challenge", "{ch}");
    (ne, raw32(&ch["nonce"]))
}

/// The share for that exchange, made with `code`, and the engine's answer.
async fn late_share(c: &mut Client, port: u16, code: &str, ne: &[u8; 32], ng: &[u8; 32]) -> Value {
    let party = Party::new(Role::Extension, code, ORIGIN, port, ne, ng, &seed()).unwrap();
    let id = c
        .send(json!({"type": "pair_share", "share": b64(&party.share())}))
        .await;
    c.answer_to(&id).await.unwrap()
}

/// The open code `code` still has all five attempts: five exchanges reach
/// `pair_reply`, and only then is a `pair` answered `all_started`.
async fn has_all_five(port: u16, code: &str) {
    let mut held = Vec::new();
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        let mut h = Client::connect(port, Some(ORIGIN)).await.unwrap();
        h.pair_to_reply(port, code).await.unwrap();
        held.push(h);
    }
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let id = c
        .send(json!({"type": "pair", "nonce": b64(&nonce())}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "all_started");
}

/// What ends the code between an exchange's `pair` and its `pair_share`.
enum Between {
    Replaced,
    Cancelled,
    Used,
    Void,
}

/// An exchange is bound to the code that was open at its `pair`. When that
/// code has ended before the share comes, the share is answered with how it
/// ended and costs the code open now nothing, even when it was made with
/// that newer code.
async fn a_late_share_is_told_how_its_code_ended(between: Between, cause: &str) {
    let mut env = Env::new().await;
    let port = env.port();
    let first = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let (ne, ng) = pair_only(&mut c).await;
    let open = match between {
        Between::Replaced => env.engine().start_pairing().unwrap().code,
        Between::Cancelled => {
            assert!(env.engine().cancel_pairing());
            env.engine().start_pairing().unwrap().code
        }
        Between::Used => {
            let mut d = Client::connect(port, Some(ORIGIN)).await.unwrap();
            d.pair(port, &first).await.unwrap();
            assert_eq!(
                ends(&mut env).await,
                [format!("paired {ORIGIN}"), "closed Paired".into()]
            );
            env.engine().start_pairing().unwrap().code
        }
        Between::Void => {
            let mut held = Vec::new();
            for _ in 0..PAIRING_MAX_ATTEMPTS {
                let mut h = Client::connect(port, Some(ORIGIN)).await.unwrap();
                h.pair_to_reply(port, &first).await.unwrap();
                held.push(h);
            }
            for mut h in held {
                let id = h
                    .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&[9; 64])}))
                    .await;
                h.answer_to(&id).await.unwrap();
            }
            assert_eq!(ends(&mut env).await, ["closed Attempts"]);
            // The five failures also locked pairing; the user ends the lock.
            assert!(env.engine().unlock_pairing());
            env.engine().start_pairing().unwrap().code
        }
    };
    let e = late_share(&mut c, port, &open, &ne, &ng).await;
    assert_eq!(cause_of(&e), cause);
    assert_eq!(c.closed_with().await, Some(1008));
    has_all_five(port, &open).await;
    env.stop().await;
}

#[tokio::test]
async fn a_share_after_the_code_was_replaced_is_told_replaced() {
    a_late_share_is_told_how_its_code_ended(Between::Replaced, "replaced").await;
}

#[tokio::test]
async fn a_share_after_the_code_was_cancelled_is_told_cancelled() {
    a_late_share_is_told_how_its_code_ended(Between::Cancelled, "cancelled").await;
}

#[tokio::test]
async fn a_share_after_the_code_was_used_is_told_used() {
    a_late_share_is_told_how_its_code_ended(Between::Used, "used").await;
}

#[tokio::test]
async fn a_share_after_the_code_went_void_is_told_attempts() {
    a_late_share_is_told_how_its_code_ended(Between::Void, "attempts").await;
}

#[tokio::test]
async fn the_query_and_the_fifth_wrong_tag_carry_their_causes() {
    let mut env = Env::new().await;
    let port = env.port();
    // No code was ever opened.
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let id = c
        .send(json!({"type": "pair", "nonce": b64(&nonce())}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "none_open");
    // All five attempts started: a sixth is refused, with no event.
    let code = env.engine().start_pairing().unwrap().code;
    let mut held = Vec::new();
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        let mut h = Client::connect(port, Some(ORIGIN)).await.unwrap();
        held.push((h.pair_to_reply(port, &code).await.unwrap(), h));
    }
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let id = c
        .send(json!({"type": "pair", "nonce": b64(&nonce())}))
        .await;
    assert_eq!(cause_of(&c.answer_to(&id).await.unwrap()), "all_started");
    // Each of the five sends a wrong tag; the fifth is told the code is void.
    let n = held.len();
    for (i, ((_, _), mut h)) in held.into_iter().enumerate() {
        let id = h
            .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&[9; 64])}))
            .await;
        let e = h.answer_to(&id).await.unwrap();
        if i + 1 < n {
            assert_eq!(e["code"], "bad_code", "{e}");
            assert!(e.get("cause").is_none(), "{e}");
        } else {
            assert_eq!(cause_of(&e), "attempts");
        }
    }
    assert_eq!(ends(&mut env).await, ["closed Attempts"]);
    env.stop().await;
}

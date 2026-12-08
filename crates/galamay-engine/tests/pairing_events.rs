//! Every way a pairing code ends: the status stops listing it at that
//! moment, and one `pairing_closed` event says why, in text and as a cause.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{EngineEvent, PAIRING_MAX_ATTEMPTS, PairingClosedCause};
use galamay_protocol::auth;
use serde_json::json;
use tokio::sync::broadcast::error::TryRecvError;

/// Waits for the next `pairing_closed`, then checks that no second one
/// follows and that the status no longer lists a code.
async fn closed_once(env: &mut Env) -> (PairingClosedCause, String) {
    let e = env
        .event(|e| matches!(e, EngineEvent::PairingClosed { .. }))
        .await;
    let EngineEvent::PairingClosed { reason, cause } = e else {
        unreachable!()
    };
    assert!(!env.engine().status().await.unwrap().pairing_open);
    tokio::time::sleep(QUIET).await;
    loop {
        match env.events.try_recv() {
            Ok(EngineEvent::PairingClosed { cause: again, .. }) => {
                panic!("a second pairing_closed ({again:?}) after {cause:?}")
            }
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
        }
    }
    (cause, reason)
}

fn open(env: &Env) -> String {
    env.engine().start_pairing().unwrap().code
}

async fn is_open(env: &Env) -> bool {
    env.engine().status().await.unwrap().pairing_open
}

#[tokio::test]
async fn the_event_carries_a_cause_for_the_apps() {
    let v = serde_json::to_value(EngineEvent::PairingClosed {
        reason: "r".into(),
        cause: PairingClosedCause::Attempts,
    })
    .unwrap();
    assert_eq!(
        v,
        json!({"event": "pairing_closed", "reason": "r", "cause": "attempts"})
    );
    for (c, s) in [
        (PairingClosedCause::Paired, "paired"),
        (PairingClosedCause::Attempts, "attempts"),
        (PairingClosedCause::Expired, "expired"),
        (PairingClosedCause::Replaced, "replaced"),
        (PairingClosedCause::Cancelled, "cancelled"),
        (PairingClosedCause::Error, "error"),
        (PairingClosedCause::Unfinished, "unfinished"),
    ] {
        assert_eq!(serde_json::to_value(c).unwrap(), s);
    }
}

#[tokio::test]
async fn pairing_ends_the_code_as_paired() {
    let mut env = Env::new().await;
    let code = open(&env);
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    c.pair(env.port(), &code).await.unwrap();
    let (cause, reason) = closed_once(&mut env).await;
    assert_eq!(cause, PairingClosedCause::Paired);
    assert_eq!(reason, "An extension paired.");
    env.stop().await;
}

#[tokio::test]
async fn five_wrong_codes_end_the_code_at_once() {
    let mut env = Env::new().await;
    let code = open(&env);
    let n: u32 = code.parse().unwrap();
    let port = env.port();
    for k in 1..=PAIRING_MAX_ATTEMPTS {
        assert!(is_open(&env).await, "before wrong code {k}");
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        let guess = format!("{:06}", (n + k) % 1_000_000);
        assert!(c.pair(port, &guess).await.is_err());
    }
    let (cause, reason) = closed_once(&mut env).await;
    assert_eq!(cause, PairingClosedCause::Attempts);
    assert!(reason.contains("failed or were not finished"), "{reason}");
    env.stop().await;
}

#[tokio::test]
async fn five_unfinished_pairings_end_the_code_when_the_last_connection_closes() {
    // Each exchange sends its share and stops. Each attempt fails when its
    // connection closes; after the fifth the code ends, without waiting
    // for anyone to ask.
    let mut env = Env::new().await;
    let code = open(&env);
    let port = env.port();
    let mut held = Vec::new();
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        c.pair_to_reply(port, &code).await.unwrap();
        held.push(c);
    }
    // All five started, none over: the code can still pair through one of
    // them, so it is still listed, and nothing was reported.
    assert!(is_open(&env).await);
    let last = held.pop().unwrap();
    for c in held {
        c.close().await;
    }
    tokio::time::sleep(QUIET).await;
    assert!(is_open(&env).await);
    last.close().await;
    let (cause, _) = closed_once(&mut env).await;
    assert_eq!(cause, PairingClosedCause::Attempts);
    env.stop().await;
}

#[tokio::test]
async fn unfinished_pairings_fail_at_the_exchange_deadline() {
    // The same five, held open: the 10-second deadline of an exchange
    // closes them, and the code ends then.
    let mut env = Env::new().await;
    let code = open(&env);
    let port = env.port();
    let mut held = Vec::new();
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        c.pair_to_reply(port, &code).await.unwrap();
        held.push(c);
    }
    env.advance(Duration::from_secs(11)).await;
    for c in &mut held {
        assert_eq!(c.closed_with().await, Some(1008));
    }
    let (cause, _) = closed_once(&mut env).await;
    assert_eq!(cause, PairingClosedCause::Attempts);
    env.stop().await;
}

#[tokio::test]
async fn a_query_alone_never_counts() {
    // `pair` without a share, closed or timed out: no attempt.
    let mut env = Env::new().await;
    let code = open(&env);
    let port = env.port();
    for _ in 0..8 {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        let id = c
            .send(json!({"type": "pair", "nonce": b64(&nonce())}))
            .await;
        assert_eq!(c.answer_to(&id).await.unwrap()["type"], "pair_challenge");
        c.close().await;
    }
    env.advance(Duration::from_secs(11)).await;
    assert!(is_open(&env).await);
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    env.token = Some(c.pair(port, &code).await.unwrap());
    assert_eq!(closed_once(&mut env).await.0, PairingClosedCause::Paired);
    env.stop().await;
}

#[tokio::test]
async fn an_honest_extension_that_gets_cut_off_four_times_still_pairs() {
    // The extension sends its share and its connection drops before the
    // tag (a service worker stopped, say): one attempt each time. Four of
    // those leave the fifth try, which pairs.
    let mut env = Env::new().await;
    let code = open(&env);
    let port = env.port();
    for _ in 0..PAIRING_MAX_ATTEMPTS - 1 {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        c.pair_to_reply(port, &code).await.unwrap();
        drop(c);
    }
    tokio::time::sleep(QUIET).await;
    assert!(is_open(&env).await);
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    env.token = Some(c.pair(port, &code).await.unwrap());
    assert_eq!(closed_once(&mut env).await.0, PairingClosedCause::Paired);
    env.stop().await;
}

#[tokio::test]
async fn an_exchange_running_when_the_others_fail_is_not_voided() {
    // The honest exchange is one of the five counted: the other four
    // cannot end the code under it, wrong or unfinished.
    let mut env = Env::new().await;
    let code = open(&env);
    let n: u32 = code.parse().unwrap();
    let port = env.port();
    let mut honest = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let (party, reply) = honest.pair_to_reply(port, &code).await.unwrap();
    for k in 1..=2u32 {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        assert!(
            c.pair(port, &format!("{:06}", (n + k) % 1_000_000))
                .await
                .is_err()
        );
    }
    for _ in 0..2 {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        c.pair_to_reply(port, &code).await.unwrap();
        c.close().await;
    }
    tokio::time::sleep(QUIET).await;
    assert!(is_open(&env).await);
    let keys = party.finish(&raw32(&reply["share"])).unwrap();
    let id = honest
        .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
        .await;
    assert_eq!(honest.answer_to(&id).await.unwrap()["type"], "paired");
    honest.hello(port, &keys.link_key).await.unwrap();
    assert_eq!(closed_once(&mut env).await.0, PairingClosedCause::Paired);
    env.stop().await;
}

#[tokio::test]
async fn expiry_ends_the_code_without_anyone_asking() {
    let mut env = Env::new().await;
    open(&env);
    env.advance(Duration::from_secs(119)).await;
    assert!(is_open(&env).await);
    env.advance(Duration::from_secs(2)).await;
    let (cause, reason) = closed_once(&mut env).await;
    assert_eq!(cause, PairingClosedCause::Expired);
    assert_eq!(reason, "The pairing code expired.");
    env.stop().await;
}

#[tokio::test]
async fn expiry_noticed_by_a_pair_query_is_reported_too() {
    // A `pair` that arrives after the 120 seconds, before the engine's
    // own check: the code ends there, and is reported there, once.
    let mut env = Env::new().await;
    let code = open(&env);
    env.clock.advance(Duration::from_secs(121));
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    assert_eq!(
        c.pair(env.port(), &code).await,
        Err(ExchangeEnd::Error("pairing_closed".into()))
    );
    assert_eq!(closed_once(&mut env).await.0, PairingClosedCause::Expired);
    env.stop().await;
}

#[tokio::test]
async fn starting_again_ends_the_old_code_as_replaced_before_opening_the_new() {
    let mut env = Env::new().await;
    open(&env);
    open(&env);
    let mut seen = Vec::new();
    for _ in 0..3 {
        let e = env
            .event(|e| {
                matches!(
                    e,
                    EngineEvent::PairingClosed { .. } | EngineEvent::PairingOpened { .. }
                )
            })
            .await;
        seen.push(match e {
            EngineEvent::PairingClosed { cause, .. } => format!("closed {cause:?}"),
            _ => "opened".to_owned(),
        });
    }
    assert_eq!(seen, ["opened", "closed Replaced", "opened"]);
    assert!(is_open(&env).await);
    env.stop().await;
}

#[tokio::test]
async fn cancelling_ends_the_code_once() {
    let mut env = Env::new().await;
    open(&env);
    assert!(env.engine().cancel_pairing());
    assert!(!env.engine().cancel_pairing());
    let (cause, reason) = closed_once(&mut env).await;
    assert_eq!(cause, PairingClosedCause::Cancelled);
    assert_eq!(reason, "Pairing was cancelled.");
    env.stop().await;
}

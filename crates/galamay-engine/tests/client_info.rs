//! The browser's details (section 3, `client_info`): taken once, only from
//! a session that is proven; `hello.client` is read and ignored.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::json;

async fn browser(env: &Env) -> Option<serde_json::Value> {
    let st = env.engine().status().await.unwrap();
    let p = st.pairing.unwrap();
    p.client.map(|c| serde_json::to_value(c).unwrap())
}

#[tokio::test]
async fn the_details_arrive_only_with_client_info_after_the_session_is_proven() {
    let mut env = Env::new().await;
    let token = env.pair().await;
    assert_eq!(browser(&env).await, None);
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    // A hello that still carries `client`, as an older extension sent it.
    let ne = nonce();
    let id = c
        .send(
            json!({"type": "hello", "nonce": b64(&ne), "ext_version": "1.2.3",
            "client": {"browser": "Old", "browser_version": "1", "platform": "Nowhere"}}),
        )
        .await;
    let ch = c.answer_to(&id).await.unwrap();
    assert_eq!(ch["type"], "challenge");
    let ng = raw32(&ch["nonce"]);
    let proof = galamay_protocol::auth::proof(
        &token,
        galamay_protocol::auth::Label::LinkExtension,
        env.port(),
        &ne,
        &ng,
    );
    let id = c.send(json!({"type": "prove", "proof": b64(&proof)})).await;
    let w = c.answer_to(&id).await.unwrap();
    assert_eq!(w["type"], "welcome");
    // Nothing of the hello's `client` is kept; the version still is.
    let st = env.engine().status().await.unwrap();
    let p = st.pairing.unwrap();
    assert!(p.client.is_none(), "{p:?}");
    assert_eq!(p.ext_version.as_deref(), Some("1.2.3"));
    assert!(p.last_connected_at.is_some());
    let paired_at = p.paired_at;
    // The details come with client_info.
    c.send(json!({"type": "client_info", "browser": "Edge", "browser_version": "131", "platform": "Windows"}))
        .await;
    c.sync().await;
    let got = browser(&env).await.unwrap();
    assert_eq!(
        got,
        json!({"browser": "Edge", "browser_version": "131", "platform": "Windows"})
    );
    // A second one on the same session is ignored.
    c.send(json!({"type": "client_info", "browser": "Other"}))
        .await;
    c.sync().await;
    assert_eq!(browser(&env).await.unwrap()["browser"], "Edge");
    assert!(c.closed.is_none());
    let st = env.engine().status().await.unwrap().pairing.unwrap();
    assert_eq!(st.paired_at, paired_at);
    assert_eq!(st.ext_version.as_deref(), Some("1.2.3"));
    // The next session may say it again.
    let mut c2 = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    c2.hello(env.port(), &token).await.unwrap();
    c2.send(json!({"type": "client_info", "browser": "Brave"}))
        .await;
    c2.sync().await;
    assert_eq!(
        browser(&env).await.unwrap(),
        json!({"browser": "Brave"}),
        "the newest details replace the old ones whole"
    );
    env.stop().await;
}

#[tokio::test]
async fn client_info_before_the_session_is_proven_is_refused_like_other_early_messages() {
    let mut env = Env::new().await;
    let token = env.pair().await;
    // On a fresh connection.
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    let id = c
        .send(json!({"type": "client_info", "browser": "Edge"}))
        .await;
    let e = c.answer_to(&id).await.unwrap();
    assert_eq!(e["type"], "error");
    assert_eq!(e["code"], "bad_message");
    assert!(c.closed_with().await.is_some());
    // Between hello and prove.
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    let id = c
        .send(json!({"type": "hello", "nonce": b64(&nonce()), "ext_version": "1"}))
        .await;
    assert_eq!(c.answer_to(&id).await.unwrap()["type"], "challenge");
    let id = c
        .send(json!({"type": "client_info", "browser": "Edge"}))
        .await;
    let e = c.answer_to(&id).await.unwrap();
    assert_eq!(e["code"], "bad_message");
    assert!(c.closed_with().await.is_some());
    assert_eq!(browser(&env).await, None, "nothing was kept");
    // A client that proved, then sends garbage: refused, not stored.
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    c.hello(env.port(), &token).await.unwrap();
    c.send(json!({"type": "client_info", "browser": ""})).await;
    c.error("bad_message").await;
    c.send(json!({"type": "client_info", "browser": "x".repeat(33)}))
        .await;
    c.error("bad_message").await;
    c.send(json!({"type": "client_info", "browser": "Ed\u{7}ge"}))
        .await;
    c.error("bad_message").await;
    assert_eq!(browser(&env).await, None);
    // A refused one does not use up the session's single client_info.
    c.send(json!({"type": "client_info", "browser": "Chrome"}))
        .await;
    c.sync().await;
    assert_eq!(browser(&env).await.unwrap()["browser"], "Chrome");
    env.stop().await;
}

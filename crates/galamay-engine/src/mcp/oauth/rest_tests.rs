//! Services that answer oddly while a sign-in is found, made, renewed or
//! ended, and a data folder that cannot be written.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::listener::Listener;
use super::protocol::{self, ClientCreds, Net, TokenFailure, Tokens};
use super::{Auth, MCP_SIGNIN_FILE, Plan, SignIns};
use crate::mcp::config::McpConfig;
use crate::web::net::{Boxed, Resolve};

/// Names of the tests: `intranet.example` is in the network, `silent.example`
/// is never answered, every other name is not found.
struct Names;

impl Resolve for Names {
    fn resolve(&self, host: &str) -> Boxed<io::Result<Vec<IpAddr>>> {
        let host = host.to_owned();
        Box::pin(async move {
            match host.as_str() {
                "intranet.example" => Ok(vec![IpAddr::from([10, 0, 0, 1])]),
                "silent.example" => std::future::pending().await,
                _ => Err(io::Error::from(io::ErrorKind::NotFound)),
            }
        })
    }
}

#[derive(Clone)]
struct Answer {
    status: u16,
    body: String,
    after: Duration,
}

/// A stand-in that gives the answer set for a path, and 404 for any other.
#[derive(Default)]
struct Stand {
    base: String,
    answers: Mutex<std::collections::HashMap<String, Answer>>,
    /// The path and body of every request.
    seen: Mutex<Vec<(String, String)>>,
}

impl Stand {
    fn on(&self, path: &str, status: u16, body: impl ToString) {
        self.slow(path, status, body, Duration::ZERO);
    }

    fn slow(&self, path: &str, status: u16, body: impl ToString, after: Duration) {
        self.answers.lock().unwrap().insert(
            path.to_owned(),
            Answer {
                status,
                body: body.to_string(),
                after,
            },
        );
    }

    fn paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.0.clone())
            .collect()
    }

    fn bodies(&self, path: &str) -> Vec<String> {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .filter(|s| s.0 == path)
            .map(|s| s.1.clone())
            .collect()
    }

    /// The metadata of the server at `/mcp` and of the authorization server
    /// `issuer`, which signs in at this stand.
    fn issuer(&self, issuer: &str) {
        self.on(
            "/.well-known/oauth-protected-resource/mcp",
            200,
            json!({"resource": self.url(), "authorization_servers": [issuer]}),
        );
        let at = issuer.strip_prefix(&self.base).unwrap_or_default();
        self.on(
            &format!("/.well-known/oauth-authorization-server{at}"),
            200,
            self.metadata(issuer),
        );
    }

    fn metadata(&self, issuer: &str) -> Value {
        let base = &self.base;
        json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "registration_endpoint": format!("{base}/register"),
            "revocation_endpoint": format!("{base}/revoke"),
            "code_challenge_methods_supported": ["S256"],
        })
    }

    fn url(&self) -> String {
        format!("{}/mcp", self.base)
    }

    async fn serve(self: Arc<Self>, mut sock: TcpStream) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let (path, body) = loop {
            let n = sock.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                return;
            }
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf).into_owned();
            let Some((head, body)) = text.split_once("\r\n\r\n") else {
                continue;
            };
            let len: usize = head
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .map_or(0, |(_, v)| v.trim().parse().unwrap());
            if body.len() >= len {
                let target = head.split(' ').nth(1).unwrap_or("");
                let path = target.split('?').next().unwrap_or("");
                break (path.to_owned(), body.to_owned());
            }
        };
        self.seen.lock().unwrap().push((path.clone(), body));
        let answer = self.answers.lock().unwrap().get(&path).cloned();
        let answer = answer.unwrap_or(Answer {
            status: 404,
            body: String::new(),
            after: Duration::ZERO,
        });
        tokio::time::sleep(answer.after).await;
        let response = format!(
            "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            answer.status,
            answer.body.len(),
            answer.body
        );
        let _ = sock.write_all(response.as_bytes()).await;
    }
}

async fn stand() -> Arc<Stand> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let stand = Arc::new(Stand {
        base: format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port()),
        ..Stand::default()
    });
    let serving = stand.clone();
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            tokio::spawn(serving.clone().serve(sock));
        }
    });
    stand
}

fn net(server: &str) -> Net {
    Net::new(server, Arc::new(Names)).unwrap()
}

fn creds() -> ClientCreds {
    ClientCreds {
        id: "client".into(),
        secret: None,
        secret_in_form: false,
    }
}

/// An address on this computer where nothing listens.
async fn closed_address() -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())
}

async fn why(net: &Net, challenge: &[String]) -> String {
    protocol::discover(net, challenge).await.unwrap_err()
}

#[test]
fn what_is_no_address_token_or_error_code_is_not_taken() {
    let data = url::Url::parse("data:text/plain,x").unwrap();
    assert!(!protocol::related(&data, &data));
    assert!(Net::new("no address", Arc::new(Names)).is_err());
    assert!(!protocol::plain_token(""));
    assert!(!protocol::plain_token(&"a".repeat(8 * 1024 + 1)));
    assert_eq!(protocol::error_code(""), None);
    assert_eq!(protocol::error_code(&"a".repeat(41)), None);
    assert_eq!(protocol::error_code("invalid_grant"), Some("invalid_grant"));
    // A server on the IPv6 loopback address may name this computer.
    assert!(
        net("http://[::1]:9/mcp")
            .address("http://[::1]:10/token")
            .is_ok()
    );
}

#[tokio::test]
async fn scopes_that_are_not_scopes_are_left_out() {
    let s = stand().await;
    s.issuer(&s.base);
    let long = "x".repeat(1_990);
    let challenge = format!("Bearer scope=\"a  ! {long} more-than-fits b\"");
    let found = protocol::discover(&net(&s.url()), &[challenge])
        .await
        .unwrap();
    assert_eq!(found.scopes, ["a", "!", long.as_str(), "b"]);
}

#[tokio::test]
async fn the_metadata_is_looked_for_where_the_addresses_say() {
    // A server at the root has one place to say where to sign in.
    let s = stand().await;
    assert!(why(&net(&s.base), &[]).await.contains("does not say"));
    assert_eq!(s.paths(), ["/.well-known/oauth-protected-resource"]);
    // An issuer below a path has three, and the last may be the one.
    let s = stand().await;
    let issuer = format!("{}/tenant", s.base);
    s.on(
        "/.well-known/oauth-protected-resource/mcp",
        200,
        json!({"resource": s.url(), "authorization_servers": [issuer]}),
    );
    s.on(
        "/tenant/.well-known/openid-configuration",
        200,
        s.metadata(&issuer),
    );
    let found = protocol::discover(&net(&s.url()), &[]).await.unwrap();
    assert_eq!(found.issuer, issuer);
    assert_eq!(
        s.paths()[1..],
        [
            "/.well-known/oauth-authorization-server/tenant",
            "/.well-known/openid-configuration/tenant",
            "/tenant/.well-known/openid-configuration",
        ]
    );
}

#[tokio::test]
async fn metadata_that_cannot_be_used_stops_the_sign_in() {
    let s = stand().await;
    let n = net(&s.url());
    let named = "Bearer resource_metadata=\"http://elsewhere.example/x\"".to_owned();
    assert!(why(&n, &[named]).await.contains("not https"));

    // The places of its metadata would be longer than an address may be.
    let long = format!("{}/{}", s.base, "a".repeat(1_960));
    s.on(
        "/.well-known/oauth-protected-resource/mcp",
        200,
        json!({"resource": s.url(), "authorization_servers": [long]}),
    );
    assert!(why(&n, &[]).await.contains("too long"));

    s.issuer(&s.base);
    let place = "/.well-known/oauth-authorization-server";
    s.on(place, 200, "no json");
    assert!(why(&n, &[]).await.contains("not JSON"));

    let with = |key: &str, value: &str| {
        let mut m = s.metadata(&s.base);
        m[key] = json!(value);
        m
    };
    for (address, said) in [
        ("http://elsewhere.example/a", "not https"),
        ("https://intranet.example/a", "network"),
        ("https://nowhere.example/a", "was not found"),
    ] {
        s.on(place, 200, with("authorization_endpoint", address));
        let why = why(&n, &[]).await;
        assert!(why.contains(said), "{address}: {why}");
    }
    let mut none = s.metadata(&s.base);
    none.as_object_mut()
        .unwrap()
        .remove("authorization_endpoint");
    s.on(place, 200, none);
    let why = why(&n, &[]).await;
    assert!(why.contains("authorization_endpoint"), "{why}");
}

#[tokio::test]
async fn a_registration_or_token_address_that_cannot_be_used_is_said() {
    let s = stand().await;
    let n = net(&s.url());
    let bad = "http://elsewhere.example/t";
    let uri = "http://127.0.0.1:1/back";
    let why = protocol::register(&n, bad, uri, &[]).await.err().unwrap();
    assert!(why.contains("not https"), "{why}");
    let closed = closed_address().await;
    assert!(protocol::register(&n, &closed, uri, &[]).await.is_err());
    let got = protocol::token(&n, bad, &creds(), "r", &[]).await;
    assert!(matches!(got, Err(TokenFailure::Other(w)) if w.contains("not https")));
    assert!(!protocol::revoke(&n, bad, &creds(), "t", "access_token").await);
    // A lifetime that is neither a number nor a text of one is none.
    s.on(
        "/token",
        200,
        json!({"access_token": "abc", "token_type": "Bearer", "expires_in": true}),
    );
    let endpoint = format!("{}/token", s.base);
    let got = protocol::token(&n, &endpoint, &creds(), "r", &[]).await;
    assert_eq!(got.ok().unwrap().expires_in, None);
    // A lifetime given as text counts.
    s.on(
        "/token",
        200,
        json!({"access_token": "abc", "token_type": "Bearer", "expires_in": "90"}),
    );
    let endpoint = format!("{}/token", s.base);
    let got = protocol::token(&n, &endpoint, &creds(), "r", &[]).await;
    assert_eq!(got.ok().unwrap().expires_in, Some(90));
}

/// Both waits are the 20 seconds one request may take.
#[tokio::test]
async fn a_name_and_a_service_that_do_not_answer_are_given_up() {
    let s = stand().await;
    s.slow("/token", 200, "{}", Duration::from_secs(60));
    let n = net(&s.url());
    let to = n.address("https://silent.example/a").unwrap();
    let endpoint = format!("{}/token", s.base);
    let creds = creds();
    let (name, token) = tokio::join!(
        n.check_name(&to),
        protocol::token(&n, &endpoint, &creds, "r", &[])
    );
    assert!(name.unwrap_err().contains("took too long"));
    let token = token.err().unwrap().words();
    assert!(token.contains("within 20 seconds"), "{token}");
}

struct Setup {
    dir: tempfile::TempDir,
    signins: SignIns,
    _changed: mpsc::UnboundedReceiver<()>,
}

fn open_at(dir: tempfile::TempDir) -> (Setup, Option<String>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let (signins, warning) = SignIns::open(dir.path(), Arc::new(Names), tx);
    let setup = Setup {
        dir,
        signins,
        _changed: rx,
    };
    (setup, warning)
}

fn setup() -> Setup {
    open_at(tempfile::tempdir().unwrap()).0
}

/// A sign-in kept from before, for the server `far` at `url`.
fn kept(url: &str, grant: Value) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let file = json!({"servers": {"far": {"url": url, "grant": grant}}});
    std::fs::write(dir.path().join(MCP_SIGNIN_FILE), file.to_string()).unwrap();
    let (s, warning) = open_at(dir);
    assert_eq!(warning, None);
    s
}

fn grant(base: &str, more: Value) -> Value {
    let mut g = json!({
        "id": "g1",
        "issuer": base,
        "resource": base,
        "token_endpoint": format!("{base}/token"),
        "client": {"id": "client"},
        "access": "access-token-one",
    });
    for (k, v) in more.as_object().unwrap() {
        g[k] = v.clone();
    }
    g
}

impl Setup {
    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(MCP_SIGNIN_FILE)).unwrap_or_default()
    }

    /// From now on the file cannot be written.
    fn block_writing(&self) {
        let tmp = self.dir.path().join(format!("{MCP_SIGNIN_FILE}.tmp"));
        std::fs::create_dir(tmp).unwrap();
    }

    fn plan_of(&self) -> Arc<Plan> {
        self.signins.state().session("far").plan.clone().unwrap()
    }
}

#[test]
fn a_sign_in_file_that_cannot_be_opened_is_said() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(MCP_SIGNIN_FILE)).unwrap();
    let (s, warning) = open_at(dir);
    assert!(warning.unwrap().contains("sign in again"));
    assert!(!s.signins.view("far", "http://127.0.0.1:1/", false).stored);
}

#[tokio::test]
async fn a_typed_client_belongs_to_the_address_and_service_it_was_typed_for() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    let typed = |secret| {
        let (signins, url) = (s.signins.clone(), url.clone());
        async move {
            signins
                .start("far", &url, Some("my-client"), secret, false, || {})
                .await
                .unwrap()
        }
    };
    typed(Some("my-client-secret")).await;
    // An empty secret for the same ID keeps the one typed before.
    s.signins.plan("far", &url, &[]).await.unwrap();
    typed(None).await;
    assert!(s.file().contains("my-client-secret"));

    let again = s.signins.plan("far", &url, &[]).await.unwrap();
    assert_eq!(again.client_id, "my-client");
    stand.issuer(&format!("{}/other", stand.base));
    let other = s.signins.plan("far", &url, &[]).await.unwrap();
    assert_eq!(other.client_id, "", "another service");

    // Another address: nothing of the old one is kept.
    stand.issuer(&stand.base);
    s.signins.plan("far", &url, &[]).await.unwrap();
    typed(Some("my-client-secret")).await;
    stand.on(
        "/.well-known/oauth-protected-resource/moved",
        200,
        json!({"resource": stand.base, "authorization_servers": [stand.base]}),
    );
    let moved = format!("{}/moved", stand.base);
    let plan = s.signins.plan("far", &moved, &[]).await.unwrap();
    assert_eq!(plan.client_id, "");
    assert!(!s.file().contains("my-client"));
}

#[tokio::test]
async fn a_plan_or_typed_client_that_cannot_be_saved_is_said() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    let s = setup();
    let url = stand.url();
    assert!(s.signins.plan("far", "no address", &[]).await.is_err());
    s.signins.plan("far", &url, &[]).await.unwrap();
    s.block_writing();
    let why = s
        .signins
        .start("far", &url, Some("my-client"), None, false, || {})
        .await
        .unwrap_err();
    assert!(why.contains("could not be saved"), "{why}");
    let why = s.signins.plan("far", &url, &[]).await.unwrap_err();
    assert!(why.contains("could not be saved"), "{why}");
}

#[tokio::test]
async fn a_sign_in_given_up_while_it_begins_does_not_go_on() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.slow(
        "/register",
        201,
        json!({"client_id": "registered"}),
        Duration::from_millis(400),
    );
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    let (signins, at) = (s.signins.clone(), url.clone());
    let starting =
        tokio::spawn(async move { signins.start("far", &at, None, None, false, || {}).await });
    while !stand.paths().contains(&"/register".to_owned()) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    s.signins.cancel("far");
    let why = starting.await.unwrap().unwrap_err();
    assert!(why.contains("cancelled"), "{why}");
    assert_ne!(s.signins.view("far", &url, false).state, "waiting");
}

#[tokio::test]
async fn a_registration_that_is_refused_is_the_failure_shown() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.on(
        "/register",
        400,
        json!({"error": "invalid_client_metadata"}),
    );
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    let why = s
        .signins
        .start("far", &url, None, None, false, || {})
        .await
        .unwrap_err();
    assert!(why.contains("invalid_client_metadata"), "{why}");
    let view = s.signins.view("far", &url, false);
    assert_eq!(view.state, "failed");
    assert_eq!(view.error, Some(why));
}

fn tokens() -> Tokens {
    Tokens {
        access: "access-token-new".into(),
        refresh: None,
        expires_in: None,
        scopes: None,
    }
}

#[tokio::test]
async fn an_answer_that_comes_too_late_is_not_kept() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.on("/register", 201, json!({"client_id": "registered"}));
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    let plan = s.plan_of();
    let (authorize, flow, _listener) = s
        .signins
        .begin("far", &url, &plan, None, None)
        .await
        .unwrap();
    // No scopes were named, so none are asked for.
    assert!(!authorize.contains("scope="), "{authorize}");
    let attempt = s.signins.state().session("far").attempt;
    s.signins.cancel("far");
    assert!(!s.signins.finished("far", attempt, &flow, Ok(tokens())));
    assert!(!s.signins.view("far", &url, false).stored);

    // The server was removed while the browser was away.
    s.signins.retain(&McpConfig::default()).unwrap();
    let mut st = s.signins.state();
    let why = s.signins.keep(&mut st, "far", &flow, tokens()).unwrap_err();
    assert!(why.contains("was changed"), "{why}");
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_saved_leaves_what_was_there() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.on("/register", 201, json!({"client_id": "registered"}));
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    let plan = s.plan_of();
    let (_, flow, _listener) = s
        .signins
        .begin("far", &url, &plan, None, None)
        .await
        .unwrap();
    s.block_writing();
    let mut st = s.signins.state();
    let why = s.signins.keep(&mut st, "far", &flow, tokens()).unwrap_err();
    assert!(why.contains("could not be saved"), "{why}");
    drop(st);
    assert!(!s.signins.view("far", &url, false).stored);
}

#[tokio::test]
async fn signing_out_says_what_could_not_be_done() {
    let stand = stand().await;
    let url = stand.url();
    let with = |more| kept(&url, grant(&stand.base, more));

    let s = with(json!({}));
    assert_eq!(s.signins.sign_out("unknown", &url).await, Ok(None));
    let said = s.signins.sign_out("far", &url).await.unwrap().unwrap();
    assert!(said.contains("no address to end"), "{said}");
    assert!(!s.file().contains("access-token-one"));
    assert_eq!(s.signins.sign_out("far", &url).await, Ok(None));

    stand.on("/revoke", 500, "");
    let revoke = json!({"revocation_endpoint": format!("{}/revoke", stand.base)});
    let s = with(revoke.clone());
    let said = s.signins.sign_out("far", &url).await.unwrap().unwrap();
    assert!(said.contains("did not confirm"), "{said}");
    // No renewal token: only the access token is ended there.
    assert_eq!(stand.bodies("/revoke").len(), 1);

    let s = with(revoke.clone());
    s.block_writing();
    assert!(s.signins.sign_out("far", &url).await.is_err());

    let s = kept("no address", grant(&stand.base, revoke));
    assert!(s.signins.sign_out("far", "no address").await.is_err());
}

#[tokio::test]
async fn a_token_that_cannot_be_renewed_is_used_until_it_is_turned_away() {
    let stand = stand().await;
    let url = stand.url();
    let old = Some("access-token-one".to_owned());
    // No renewal token, and the time to renew has passed.
    let s = kept(&url, grant(&stand.base, json!({"refresh_at": 1})));
    let auth = s.signins.auth("far", &url);
    assert_eq!(auth.bearer().await, old);
    assert_eq!(auth.rejected(None).await, None, "nothing was sent");
    assert_eq!(auth.rejected(old.as_deref()).await, None);
    assert_eq!(auth.bearer().await, None);
    assert!(!s.file().contains("access-token-one"));
    // Signed out meanwhile.
    assert_eq!(auth.rejected(old.as_deref()).await, None);

    // The token address is out of order.
    stand.on("/token", 500, "");
    let more = json!({"refresh_at": 1, "refresh": "refresh-token-one"});
    let s = kept(&url, grant(&stand.base, more.clone()));
    let auth = s.signins.auth("far", &url);
    assert_eq!(auth.bearer().await, old);
    assert_eq!(auth.rejected(old.as_deref()).await, None);
    assert!(s.file().contains("refresh-token-one"), "kept for later");

    // A server address that cannot be read gives no token to renew with.
    let s = kept("no address", grant(&stand.base, more));
    assert_eq!(s.signins.auth("far", "no address").bearer().await, None);

    assert_eq!(Auth::none().rejected(Some("x")).await, None);
}

#[tokio::test]
async fn a_renewal_answer_keeps_what_it_does_not_replace() {
    let stand = stand().await;
    stand.on(
        "/token",
        200,
        json!({"access_token": "access-token-two", "token_type": "Bearer"}),
    );
    let url = stand.url();
    let more = json!({"refresh_at": 1, "refresh": "refresh-token-one", "scopes": ["read"]});
    let s = kept(&url, grant(&stand.base, more));
    let auth = s.signins.auth("far", &url);
    assert_eq!(auth.bearer().await, Some("access-token-two".to_owned()));
    assert!(s.file().contains("refresh-token-one"));
    assert_eq!(s.signins.view("far", &url, false).scopes, ["read"]);

    // An answer or a refusal for a sign-in that is no longer there.
    assert_eq!(s.signins.renewed("far", &url, "old", tokens()), None);
    s.signins.drop_grant("far", &url, "old");
    s.signins.drop_grant("far", "http://127.0.0.1:1/", "g1");
    assert!(s.signins.view("far", &url, false).stored);
}

#[test]
fn a_secret_in_the_name_of_a_field_is_masked_too() {
    let url = "http://127.0.0.1:1/mcp";
    let s = kept(url, grant("http://127.0.0.1:1", json!({})));
    let auth = s.signins.auth("far", url);
    let mut v = json!({"got access-token-one": [1, "access-token-one"], "other": true});
    auth.scrub(&mut v);
    assert_eq!(v, json!({"got [masked]": [1, "[masked]"], "other": true}));
}

#[tokio::test]
async fn removing_a_server_drops_its_plan_and_failure() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    s.signins.fail("other", &url, "it failed");
    s.signins.retain(&McpConfig::default()).unwrap();
    assert_eq!(s.signins.view("other", &url, false).error, None);
    let why = s
        .signins
        .start("far", &url, None, None, false, || {})
        .await
        .unwrap_err();
    assert!(why.contains("again"), "{why}");

    // The removal cannot be written down.
    s.signins.plan("far", &url, &[]).await.unwrap();
    s.block_writing();
    assert!(s.signins.retain(&McpConfig::default()).is_err());
}

#[tokio::test]
async fn removing_a_server_stops_the_wait_for_its_sign_in() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.on("/register", 201, json!({"client_id": "registered"}));
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    s.signins
        .start("far", &url, None, None, false, || {})
        .await
        .unwrap();
    assert_eq!(s.signins.view("far", &url, false).state, "waiting");
    s.signins.retain(&McpConfig::default()).unwrap();
    assert_ne!(s.signins.view("far", &url, false).state, "waiting");
}

async fn bytes_to(port: u16, bytes: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    // The listener may close before everything is read.
    let _ = s.write_all(bytes).await;
    let _ = s.shutdown().await;
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out).await;
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn requests_that_are_no_answer_leave_the_listener_waiting() {
    let listener = Listener::bind("/cb".into()).await.unwrap();
    let uri = url::Url::parse(&listener.redirect_uri()).unwrap();
    let port = uri.port().unwrap();
    let wait = tokio::spawn(async move { listener.answer("s1").await });
    let host = format!("Host: 127.0.0.1:{port}\r\n\r\n");
    let too_long = format!("GET /cb HTTP/1.1\r\nX: {}", "a".repeat(17 * 1024));
    for request in [
        String::new(),
        "GET /cb".into(),
        too_long,
        "\r\n\r\n".into(),
        "GET /cb?code=ab&state=s1 HTTP/1.1\r\n\r\n".into(),
        format!("GET /cb HTTP/1.1\r\n{host}"),
        format!("GET /cb?code=a%20b&state=s1 HTTP/1.1\r\n{host}"),
    ] {
        let page = bytes_to(port, request.as_bytes()).await;
        assert!(!page.contains("200 OK"), "{page}");
    }
    let page = bytes_to(
        port,
        format!("GET /cb?error=server_error&state=s1 HTTP/1.1\r\n{host}").as_bytes(),
    )
    .await;
    assert!(page.contains("200 OK"), "{page}");
    let answer = wait.await.unwrap().unwrap();
    assert_eq!(
        answer.code.unwrap_err(),
        "the authorization server answered with an error (server_error)"
    );
}

#[tokio::test]
async fn an_error_code_that_is_no_code_is_not_repeated() {
    let listener = Listener::bind("/cb".into()).await.unwrap();
    let port = url::Url::parse(&listener.redirect_uri())
        .unwrap()
        .port()
        .unwrap();
    let wait = tokio::spawn(async move { listener.answer("s1").await });
    let request =
        format!("GET /cb?error=%3Cb%3E&state=s1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    bytes_to(port, request.as_bytes()).await;
    let answer = wait.await.unwrap().unwrap();
    assert_eq!(
        answer.code.unwrap_err(),
        "the authorization server answered with an error"
    );
}

#[tokio::test]
async fn a_connection_reset_before_the_request_is_whole_is_dropped() {
    let listener = Listener::bind("/cb".into()).await.unwrap();
    let port = url::Url::parse(&listener.redirect_uri())
        .unwrap()
        .port()
        .unwrap();
    let wait = tokio::spawn(async move { listener.answer("s1").await });
    // As many as the listener reads at a time: were one of them kept, no
    // further request would be taken until its time to send was over.
    let mut broken = Vec::new();
    for _ in 0..16 {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(b"GET /cb").await.unwrap();
        broken.push(s);
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    broken.into_iter().for_each(reset);
    let asked = std::time::Instant::now();
    let request = format!("GET /cb?code=ab&state=s1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    bytes_to(port, request.as_bytes()).await;
    assert_eq!(wait.await.unwrap().unwrap().code, Ok("ab".to_owned()));
    // A connection that was not dropped holds its place for ten seconds.
    assert!(
        asked.elapsed() < Duration::from_secs(8),
        "{:?}",
        asked.elapsed()
    );
}

/// Closes with a reset in place of an orderly end.
#[allow(deprecated)]
fn reset(s: TcpStream) {
    s.set_linger(Some(Duration::ZERO)).unwrap();
    drop(s);
}

#[test]
fn an_address_that_cannot_be_read_counts_as_apart() {
    let page = url::Url::parse("https://login.example.com/authorize").unwrap();
    let (other, apart) = super::hosts_beside(&page, &[("tokens", "not an address")]);
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].host, "not an address");
    assert_eq!(apart, ["not an address"]);
}

#[tokio::test]
async fn a_sign_in_without_random_bytes_is_not_begun() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.on("/register", 201, json!({"client_id": "registered"}));
    let s = setup();
    let url = stand.url();
    let arm = |passes| {
        galamay_node::fault::arm("signin.random", s.dir.path(), passes, io::ErrorKind::Other)
    };
    let failing = |why: String| assert!(why.contains("signin.random"), "{why}");

    let armed = arm(0);
    failing(s.signins.plan("far", &url, &[]).await.unwrap_err());
    drop(armed);

    s.signins.plan("far", &url, &[]).await.unwrap();
    // The path to come back to, the state and the verifier, in that order.
    for passes in 0..3 {
        let armed = arm(passes);
        let why = s
            .signins
            .start("far", &url, None, None, false, || {})
            .await
            .unwrap_err();
        assert_eq!(armed.fired(), 1);
        failing(why);
        assert_eq!(s.signins.view("far", &url, false).state, "failed");
    }
}

/// Starts a sign-in with a typed client and gives the address the browser
/// is to come back to, without answering.
async fn started(s: &Setup, url: &str) -> url::Url {
    s.signins.plan("far", url, &[]).await.unwrap();
    let to = s
        .signins
        .start("far", url, Some("my-client"), None, false, || {})
        .await
        .unwrap();
    let to = url::Url::parse(&to).unwrap();
    let mut pairs = to.query_pairs();
    let back = pairs
        .find(|p| p.0 == "redirect_uri")
        .unwrap()
        .1
        .into_owned();
    let state = to
        .query_pairs()
        .find(|p| p.0 == "state")
        .unwrap()
        .1
        .into_owned();
    let mut back = url::Url::parse(&back).unwrap();
    back.query_pairs_mut()
        .append_pair("code", "the-code")
        .append_pair("state", &state);
    back
}

/// What the browser does with the answer.
async fn come_back(to: &url::Url) {
    let mut sock = TcpStream::connect(("127.0.0.1", to.port().unwrap()))
        .await
        .unwrap();
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
        &to[url::Position::BeforePath..],
        to.port().unwrap()
    );
    sock.write_all(request.as_bytes()).await.unwrap();
    let mut said = Vec::new();
    let _ = sock.read_to_end(&mut said).await;
}

async fn failed(s: &Setup, url: &str) -> String {
    for _ in 0..500 {
        if let Some(why) = s.signins.view("far", url, false).error {
            return why;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no failure");
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_kept_leaves_nothing_behind() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    stand.on(
        "/token",
        200,
        json!({"access_token": "new-access-token", "token_type": "bearer"}),
    );
    let url = stand.url();

    // No random bytes for the name of the sign-in.
    let s = setup();
    let back = started(&s, &url).await;
    let armed = galamay_node::fault::arm("signin.random", s.dir.path(), 0, io::ErrorKind::Other);
    come_back(&back).await;
    assert!(failed(&s, &url).await.contains("signin.random"));
    drop(armed);
    assert!(!s.signins.view("far", &url, false).stored);

    // The file cannot be written.
    let s = setup();
    let back = started(&s, &url).await;
    s.block_writing();
    come_back(&back).await;
    assert!(failed(&s, &url).await.contains("could not be saved"));
    assert!(!s.signins.view("far", &url, false).stored);
    assert!(s.signins.state().grant("far", &url).is_none());
}

#[tokio::test]
async fn an_answer_that_cannot_be_taken_is_the_failure_shown() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    let s = setup();
    let url = stand.url();
    let plan = s.signins.plan("far", &url, &[]).await.unwrap();
    // The path is the one of the typed client, so it is known beforehand.
    let path = url::Url::parse(&plan.redirect_address).unwrap();
    let under = std::path::Path::new(path.path());
    let armed = galamay_node::fault::arm("signin.listen", under, 0, io::ErrorKind::Other);
    let why = s
        .signins
        .start("far", &url, Some("my-client"), None, false, || {})
        .await
        .unwrap_err();
    assert!(why.starts_with("Galamay could not wait"), "{why}");
    drop(armed);

    s.signins.plan("far", &url, &[]).await.unwrap();
    let _armed = galamay_node::fault::arm("signin.accept", under, 0, io::ErrorKind::Other);
    let back = started(&s, &url).await;
    let _browser = TcpStream::connect(("127.0.0.1", back.port().unwrap()))
        .await
        .unwrap();
    assert!(failed(&s, &url).await.starts_with("Galamay could not take"));
}

#[tokio::test]
async fn what_is_gone_meanwhile_is_left_alone() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    // The record of the plan is not there any more.
    s.signins.state().saved.servers.clear();
    let why = s
        .signins
        .start("far", &url, Some("my-client"), None, false, || {})
        .await
        .unwrap_err();
    assert_eq!(why, "Start the sign-in again.");

    // A renewal for another address, and secrets without a sign-in.
    s.signins.plan("far", &url, &[]).await.unwrap();
    let tokens = Tokens {
        access: "late".into(),
        refresh: None,
        expires_in: None,
        scopes: None,
    };
    assert_eq!(
        s.signins.renewed("far", "http://other/", "g1", tokens),
        None
    );
    let mut said = json!("late words");
    s.signins.scrub("far", &mut said);
    assert_eq!(said, "late words");
}

#[tokio::test]
async fn keeping_only_what_the_servers_still_name() {
    let base = "http://127.0.0.1:9";
    let dir = tempfile::tempdir().unwrap();
    let file = json!({"servers": {
        "one": {"url": format!("{base}/one"), "grant": grant(base, json!({}))},
        "two": {"url": format!("{base}/two"), "grant": grant(base, json!({}))},
    }});
    std::fs::write(dir.path().join(MCP_SIGNIN_FILE), file.to_string()).unwrap();
    let (s, _) = open_at(dir);
    let config: McpConfig = serde_json::from_value(json!({"servers": [
        {"name": "two", "transport": {"kind": "http", "url": format!("{base}/two")}},
    ]}))
    .unwrap();
    s.signins.retain(&config).unwrap();
    assert!(!s.signins.view("one", &format!("{base}/one"), false).stored);
    assert!(s.signins.view("two", &format!("{base}/two"), false).stored);
}

#[tokio::test]
async fn what_comes_after_nothing_waits_any_more_is_not_kept() {
    let stand = stand().await;
    stand.issuer(&stand.base);
    let s = setup();
    let url = stand.url();
    s.signins.plan("far", &url, &[]).await.unwrap();
    let flow = super::Flow {
        plan: s.plan_of(),
        creds: creds(),
        state: "s".into(),
        verifier: "v".into(),
        redirect_uri: "http://127.0.0.1:1/".into(),
    };
    let attempt = s.signins.state().session("far").attempt;
    let tokens = Tokens {
        access: "too-late-token".into(),
        refresh: None,
        expires_in: None,
        scopes: None,
    };
    assert!(!s.signins.finished("far", attempt, &flow, Ok(tokens)));
    assert!(!s.file().contains("too-late-token"));
}

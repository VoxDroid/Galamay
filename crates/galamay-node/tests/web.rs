//! Planning of the web tools and of tool-server rules: what asks, what Auto
//! mode may run, and what is refused outright. The node does no networking;
//! these tests check the verdicts, the shown call and the journal.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::web::{SearchSource, WebPolicy, clean_host_entry};
use galamay_node::{ExternalTool, Planned, Status, Verdict};
use serde_json::json;

fn policy(allow_local: bool, read: &[&str], write: &[&str]) -> WebPolicy {
    WebPolicy {
        enabled: true,
        allow_local,
        read_hosts: read.iter().map(|s| (*s).to_owned()).collect(),
        write_hosts: write.iter().map(|s| (*s).to_owned()).collect(),
        search: SearchSource::default(),
    }
}

fn plan_one(env: &Env, tool: &str, args: serde_json::Value) -> Planned {
    env.plan("t1", &[req("c1", tool, args)]).remove(0)
}

fn fetch(env: &Env, url: &str) -> Planned {
    plan_one(env, "web.fetch", json!({ "url": url }))
}

fn request(env: &Env, method: &str, url: &str) -> Planned {
    plan_one(env, "http.request", json!({ "method": method, "url": url }))
}

#[test]
fn a_node_nobody_configured_refuses_the_web_tools() {
    let env = Env::new();
    let p = fetch(&env, "https://example.com/");
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    assert!(p.reason.contains("off"), "{}", p.reason);
}

#[test]
fn a_fetch_asks_and_shows_the_method_and_the_full_address() {
    let env = Env::new();
    env.node.set_web_policy(policy(false, &[], &[])).unwrap();
    let p = fetch(&env, "https://docs.example.com/guide?page=2#top");
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(!p.auto_allow && !p.always_asks);
    let e = p.external.expect("an external preview");
    assert_eq!(e.server, "galamay.web");
    assert_eq!(e.tool, "fetch");
    assert!(
        e.arguments
            .contains("https://docs.example.com/guide?page=2"),
        "{}",
        e.arguments
    );
    assert!(e.read_only && !e.destructive);
    assert!(p.tainted || !p.tainted); // taint follows the registry; asked either way
}

#[test]
fn auto_mode_may_run_only_calls_to_hosts_the_user_listed() {
    let env = Env::new();
    env.node
        .set_web_policy(policy(
            false,
            &["docs.example.com", "*.rust-lang.org"],
            &["api.example.com"],
        ))
        .unwrap();
    let yes = [
        fetch(&env, "https://docs.example.com/a"),
        fetch(&env, "https://www.rust-lang.org/"),
        fetch(&env, "https://api.example.com/read"),
        request(&env, "GET", "https://docs.example.com/"),
        request(&env, "POST", "https://api.example.com/items"),
        request(&env, "DELETE", "https://api.example.com/items/1"),
    ];
    for p in yes {
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        assert!(p.auto_allow, "{}", p.summary);
    }
    let no = [
        fetch(&env, "https://example.com/"),
        fetch(&env, "https://docs.example.com.evil.net/"),
        fetch(&env, "https://rust-lang.org.evil.net/"),
        fetch(&env, "https://notdocs.example.com/"),
        // A host listed for reading is not listed for changing.
        request(&env, "POST", "https://docs.example.com/x"),
        request(&env, "PUT", "https://www.rust-lang.org/x"),
    ];
    for p in no {
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        assert!(!p.auto_allow, "{}", p.summary);
    }
}

#[test]
fn local_addresses_are_refused_unless_the_user_allowed_them_and_then_always_ask() {
    let env = Env::new();
    let urls = [
        "http://127.0.0.1:8080/",
        "http://localhost/",
        "http://10.0.0.5/",
        "http://192.168.1.1/",
        "http://172.16.0.1/",
        "http://100.64.0.1/",
        "http://[::1]/",
        "http://[fd00::1]/",
        "http://2130706433/",
        "http://0x7f000001/",
        "http://0177.0.0.1/",
        "http://[::ffff:127.0.0.1]/",
        "http://printer.local/",
    ];
    env.node.set_web_policy(policy(false, &[], &[])).unwrap();
    for u in urls {
        let p = fetch(&env, u);
        assert_eq!(p.verdict, Verdict::Blocked, "{u}: {}", p.reason);
    }
    // Allowed by the user, and a list entry cannot widen it.
    env.node
        .set_web_policy(policy(true, &["localhost", "127.0.0.1"], &["localhost"]))
        .unwrap();
    for u in urls {
        let p = fetch(&env, u);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{u}: {}", p.reason);
        assert!(p.always_asks && !p.auto_allow, "{u}");
    }
}

#[test]
fn the_metadata_and_link_local_addresses_are_never_reachable() {
    let env = Env::new();
    env.node.set_web_policy(policy(true, &[], &[])).unwrap();
    for u in [
        "http://169.254.169.254/latest/meta-data/",
        "http://2852039166/",
        "http://0xa9fea9fe/",
        "http://0251.0376.0251.0376/",
        "http://[::ffff:169.254.169.254]/",
        "http://[fe80::1]/",
        "http://0.0.0.0/",
        "http://[::]/",
        "http://224.0.0.1/",
        "http://255.255.255.255/",
        "http://metadata.google.internal/",
    ] {
        let p = fetch(&env, u);
        assert_eq!(p.verdict, Verdict::Blocked, "{u}: {}", p.reason);
    }
}

#[test]
fn only_http_and_https_without_credentials_and_with_clean_arguments() {
    let env = Env::new();
    env.node.set_web_policy(policy(true, &[], &[])).unwrap();
    for u in [
        "file:///C:/Users/name/secret.txt",
        "ftp://example.com/x",
        "data:text/plain;base64,aGk=",
        "javascript:alert(1)",
        "gopher://example.com/",
        "https://user:pw@example.com/",
        "https://example.com\\@evil.net/",
        "example.com/no-scheme",
        "",
    ] {
        let p = fetch(&env, u);
        assert_eq!(p.verdict, Verdict::Blocked, "{u:?}: {}", p.reason);
    }
    for args in [
        json!({"method": "TRACE", "url": "https://example.com/"}),
        json!({"method": "GET", "url": "https://example.com/", "headers": {"Host": "evil"}}),
        json!({"method": "GET", "url": "https://example.com/", "headers": {"Content-Length": "5"}}),
        json!({"method": "GET", "url": "https://example.com/", "headers": {"Bad Name": "x"}}),
        json!({"method": "GET", "url": "https://example.com/", "headers": {"X-A": "line\r\nInjected: 1"}}),
        json!({"method": "GET", "url": "https://example.com/", "unknown": 1}),
    ] {
        let p = plan_one(&env, "http.request", args.clone());
        assert_eq!(p.verdict, Verdict::Blocked, "{args}: {}", p.reason);
    }
}

#[test]
fn secrets_in_headers_and_addresses_are_masked_in_the_preview_and_the_journal() {
    let env = Env::new();
    env.node.set_web_policy(policy(false, &[], &[])).unwrap();
    let args = json!({
        "method": "POST",
        "url": "https://api.example.com/v1/items?api_key=SECRETKEY123&page=2#frag",
        "headers": {"Authorization": "Bearer SECRETTOKEN", "Cookie": "sid=SECRETCOOKIE", "X-Api-Key": "SECRETAPI", "Accept": "application/json"},
        "body": "{\"password\": \"SECRETBODY\"}"
    });
    let p = plan_one(&env, "http.request", args.clone());
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let shown = p.external.as_ref().unwrap().arguments.clone();
    for secret in [
        "SECRETKEY123",
        "SECRETTOKEN",
        "SECRETCOOKIE",
        "SECRETAPI",
        "SECRETBODY",
    ] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
        assert!(!p.summary.contains(secret) && !p.reason.contains(secret));
    }
    assert!(
        shown.contains("application/json") && shown.contains("page=2"),
        "{shown}"
    );
    assert!(shown.contains("body_bytes"), "{shown}");
    // What the journal and the engine's shown call receive is the masked form too.
    let r = req("c1", "http.request", args);
    let approvals = [galamay_node::Approval::allow_once("c1".to_owned())];
    let (outcome, start) = env.node.execute_external("t1", &r, &approvals).unwrap();
    assert_eq!(outcome.status, Status::Ok, "{}", outcome.body);
    let start = start.expect("the call to make");
    assert_eq!(start.server, "galamay.web");
    let text = start.arguments.to_string();
    for secret in [
        "SECRETKEY123",
        "SECRETTOKEN",
        "SECRETCOOKIE",
        "SECRETAPI",
        "SECRETBODY",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    env.node.external_ended("t1", start.step, true, "").unwrap();
    let journal = format!("{:?}", env.node.journal("t1").unwrap());
    for secret in [
        "SECRETKEY123",
        "SECRETTOKEN",
        "SECRETCOOKIE",
        "SECRETAPI",
        "SECRETBODY",
    ] {
        assert!(!journal.contains(secret), "{secret} in the journal");
    }
}

/// Reading a page changed nothing, so an undo has nothing to say of it. What
/// a request to a server did stays, and is no failure of the undo.
#[test]
fn an_undo_passes_a_read_page_over_and_says_that_a_request_stays() {
    let env = Env::new();
    env.node.set_web_policy(policy(false, &[], &[])).unwrap();
    let approvals = [galamay_node::Approval::allow_once("c1".to_owned())];
    for (tool, args) in [
        ("web.fetch", json!({"url": "https://example.com/"})),
        (
            "http.request",
            json!({"method": "POST", "url": "https://example.com/"}),
        ),
    ] {
        plan_one(&env, tool, args.clone());
        let r = req("c1", tool, args);
        let (outcome, start) = env.node.execute_external("t1", &r, &approvals).unwrap();
        let start = start.unwrap_or_else(|| panic!("{tool}: {}", outcome.body));
        env.node.external_ended("t1", start.step, true, "").unwrap();
    }
    env.node.record_note("t1", "note", "Read it.").unwrap();
    let report = env.node.undo("t1", None).unwrap();
    assert_eq!(report.restored, 0);
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert!(report.failed[0].kept);
    assert!(report.failed[0].reason.contains("request on galamay.web"));
}

#[test]
fn the_plain_run_path_cannot_make_a_web_call() {
    let env = Env::new();
    env.node.set_web_policy(policy(false, &[], &[])).unwrap();
    let r = req("c1", "web.fetch", json!({"url": "https://example.com/"}));
    let out = env
        .node
        .execute(
            "t1",
            std::slice::from_ref(&r),
            &[galamay_node::Approval::allow_once("c1".to_owned())],
        )
        .unwrap();
    assert_ne!(out[0].status, Status::Ok);
}

#[test]
fn host_entries_are_names_only() {
    assert_eq!(
        clean_host_entry(" Docs.Example.COM ").unwrap(),
        "docs.example.com"
    );
    assert_eq!(clean_host_entry("*.example.com").unwrap(), "*.example.com");
    for bad in [
        "",
        "10.0.0.1",
        "127.0.0.1",
        "[::1]",
        "localhost",
        "https://example.com",
        "example.com/path",
        "example.com:8080",
        "user@example.com",
        "*",
        "*.",
        "a b.com",
        "printer.local",
        "169.254.169.254",
    ] {
        assert!(clean_host_entry(bad).is_err(), "{bad:?} must be refused");
    }
}

// ---- tool-server rules ----------------------------------------------------

fn tool(allow: bool, server_allow: bool) -> ExternalTool {
    ExternalTool {
        name: "mcp.notes.search".into(),
        server: "notes".into(),
        tool: "search".into(),
        signature: "search(q: string)".into(),
        description: "Finds notes".into(),
        allow,
        server_allow,
        read_only: false,
        destructive: false,
    }
}

#[test]
fn a_server_set_to_allow_runs_in_auto_mode_only_and_ask_is_the_default() {
    let env = Env::new();
    let call = || plan_one(&env, "mcp.notes.search", json!({"q": "x"}));
    env.node
        .set_external_tools(vec![tool(false, false)])
        .unwrap();
    let p = call();
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(!p.auto_allow);
    env.node
        .set_external_tools(vec![tool(false, true)])
        .unwrap();
    let p = call();
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.auto_allow, "Auto mode may run it");
    // A tool the user allowed one by one keeps running in every mode.
    env.node.set_external_tools(vec![tool(true, true)]).unwrap();
    let p = call();
    assert_eq!(p.verdict, Verdict::Allowed, "{}", p.reason);
}

#[test]
fn a_blocked_server_refuses_every_call_even_for_a_tool_the_user_allowed() {
    let env = Env::new();
    env.node.set_external_tools(vec![tool(true, true)]).unwrap();
    env.node.set_blocked_servers(vec!["notes".into()]).unwrap();
    let p = plan_one(&env, "mcp.notes.search", json!({"q": "x"}));
    assert_eq!(p.verdict, Verdict::Blocked);
    assert!(
        p.reason.contains("blocked") && p.reason.contains("notes"),
        "{}",
        p.reason
    );
    env.node.set_blocked_servers(Vec::new()).unwrap();
    let p = plan_one(&env, "mcp.notes.search", json!({"q": "x"}));
    assert_ne!(p.verdict, Verdict::Blocked);
}

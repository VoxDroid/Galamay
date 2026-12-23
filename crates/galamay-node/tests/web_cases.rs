//! `web.search`, and the arguments of the web tools that are refused. No test
//! here reaches the network: the node only plans.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::web::{
    QUERY_MAX, SearchSource, WebPolicy, clean_site, parse_search, parse_searxng_url, shown_search,
};
use galamay_node::{Planned, Verdict};
use serde_json::{Value, json};

fn policy(search: SearchSource, allow_local: bool, read: &[&str]) -> WebPolicy {
    WebPolicy {
        enabled: true,
        allow_local,
        read_hosts: read.iter().map(|s| (*s).to_owned()).collect(),
        write_hosts: Vec::new(),
        search,
    }
}

fn plan(e: &Env, tool: &str, args: Value) -> Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

fn searxng(address: &str) -> SearchSource {
    SearchSource::Searxng(parse_searxng_url(address).unwrap())
}

#[test]
fn the_search_source_the_user_set_decides_where_the_words_go() {
    let source = searxng("https://search.example.org/sx/");
    assert_eq!(source.name(), "SearXNG");
    assert_eq!(
        source.endpoint().unwrap().as_str(),
        "https://search.example.org/sx/search"
    );
    let url = source.request_url("two words&more").unwrap();
    assert_eq!(url.query(), Some("q=two+words%26more&format=json"));
    let url = SearchSource::default().request_url("a").unwrap();
    assert_eq!(url.as_str(), "https://html.duckduckgo.com/html/?q=a");
    assert_eq!(SearchSource::default().name(), "DuckDuckGo");
    assert_eq!(SearchSource::SearxngMissing.name(), "SearXNG");
    assert!(SearchSource::SearxngMissing.request_url("a").is_err());
    for bad in [
        "https://a.example/?q=1",
        "https://a.example/#x",
        "ftp://a.example",
        "https://name:word@a.example",
        "nonsense",
    ] {
        assert!(parse_searxng_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_search_asks_unless_its_host_is_listed_and_local_only_when_allowed() {
    let e = Env::new();
    for (source, allow_local, read, verdict, auto, words) in [
        (
            SearchSource::Duckduckgo,
            false,
            vec![],
            Verdict::NeedsApproval,
            false,
            "needs your approval",
        ),
        (
            SearchSource::Duckduckgo,
            false,
            vec!["html.duckduckgo.com"],
            Verdict::NeedsApproval,
            true,
            "Auto mode runs it",
        ),
        (
            searxng("http://127.0.0.1:8888"),
            true,
            vec!["127.0.0.1"],
            Verdict::NeedsApproval,
            false,
            "which you allowed",
        ),
        (
            searxng("http://127.0.0.1:8888"),
            false,
            vec![],
            Verdict::Blocked,
            false,
            "the search service",
        ),
        (
            SearchSource::SearxngMissing,
            false,
            vec![],
            Verdict::Blocked,
            false,
            "no address is set",
        ),
    ] {
        e.node
            .set_web_policy(policy(source.clone(), allow_local, &read))
            .unwrap();
        let p = plan(&e, "web.search", json!({"query": "rust  books\n"}));
        assert_eq!(p.verdict, verdict, "{source:?}: {}", p.reason);
        assert_eq!(p.auto_allow, auto, "{source:?}");
        assert!(p.reason.contains(words), "{source:?}: {}", p.reason);
        assert!(p.summary.contains("rust books"), "{}", p.summary);
    }
    let p = plan(&e, "web.search", json!({}));
    assert_eq!(p.verdict, Verdict::Blocked);
    assert!(p.reason.contains("query is missing"), "{}", p.reason);
}

#[test]
fn what_a_search_takes_is_checked() {
    for (args, words) in [
        (json!([1]), "must be an object"),
        (Value::Null, "query is missing"),
        (json!({"query": 1}), "query must be text"),
        (json!({"query": " \n "}), "query is empty"),
        (json!({"query": "a".repeat(QUERY_MAX + 1)}), "longer than"),
        (json!({"query": "a", "count": 0}), "count must be"),
        (json!({"query": "a", "count": "3"}), "count must be"),
        (json!({"query": "a", "site": 4}), "site must be text"),
        (json!({"query": "a", "site": "*.example.org"}), "example"),
        (json!({"query": "a", "site": "not a host"}), "not a host"),
        (json!({"query": "a", "other": 1}), "other"),
    ] {
        let why = parse_search(&args).unwrap_err();
        assert!(why.contains(words), "{args}: {why}");
    }
    let call = parse_search(&json!({
        "query": " a \t b ", "count": 500, "site": "  "
    }))
    .unwrap();
    assert_eq!(call.terms(), "a b");
    assert!(call.count_lowered);
    let call = parse_search(&json!({
        "query": "a", "count": null, "site": "Docs.Example.org"
    }))
    .unwrap();
    assert_eq!(call.terms(), "a site:docs.example.org");
    let url = SearchSource::default().endpoint().unwrap();
    assert_eq!(shown_search(&call, &url)["site"], "docs.example.org");
    assert!(clean_site("example.org").is_ok());
}

#[test]
fn what_a_request_takes_is_checked() {
    let e = Env::new();
    e.node
        .set_web_policy(policy(SearchSource::default(), false, &[]))
        .unwrap();
    let url = "https://api.example.org/";
    let request = |extra: Value| {
        let mut args = json!({"method": "POST", "url": url});
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    for (args, words) in [
        (request(json!({"method": 1})), "method must be text"),
        (request(json!({"headers": []})), "headers must be an object"),
        (request(json!({"headers": {"a": 1}})), "must be text"),
        (
            request(json!({"headers": {"A": "1", "a": "2"}})),
            "given twice",
        ),
        (request(json!({"headers": {"a": "x\ny"}})), "header"),
        (
            request(json!({"headers": {"a": "x".repeat(4_001)}})),
            "header",
        ),
        (request(json!({"body": 1})), "body must be text"),
        (json!("x"), "must be an object"),
    ] {
        let p = plan(&e, "http.request", args.clone());
        assert_eq!(p.verdict, Verdict::Blocked, "{args}: {}", p.reason);
        assert!(p.reason.contains(words), "{args}: {}", p.reason);
    }
    // A name with a percent sign that stands for nothing is left as it is.
    let p = plan(
        &e,
        "web.fetch",
        json!({"url": "https://example.org/?a%zz=1&to%6Ben=SECRET&b=%"}),
    );
    let shown = p.external.unwrap().arguments;
    assert!(
        shown.contains("a%zz=1") && !shown.contains("SECRET"),
        "{shown}"
    );
}

#[test]
fn addresses_no_name_server_is_asked_about_are_judged_by_their_shape() {
    let e = Env::new();
    e.node
        .set_web_policy(policy(SearchSource::default(), false, &[]))
        .unwrap();
    for (url, words) in [
        ("http://intranet/", "local network"),
        ("http://192.0.0.5/", "reserved"),
        ("http://192.88.99.1/", "reserved"),
        ("http://198.19.0.1/", "benchmarking"),
        ("http://[64:ff9b:1::1]/", "translation"),
        ("http://[4000::1]/", "reserved"),
        ("http://a.example.org:22/", "port 22"),
    ] {
        let p = plan(&e, "web.fetch", json!({"url": url}));
        assert_eq!(p.verdict, Verdict::Blocked, "{url}: {}", p.reason);
        assert!(p.reason.contains(words), "{url}: {}", p.reason);
    }
    let p = plan(&e, "web.fetch", json!({"url": "http://198.20.0.1/"}));
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
}

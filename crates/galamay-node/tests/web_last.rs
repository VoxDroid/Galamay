//! Judging host names and addresses, and reading the arguments of the web
//! tools, at the edges. Nothing here touches the network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_node::web::{
    HostClass, classify_host, classify_name, clean_host_entry, host_text, parse_call, parse_search,
    shown_json, shown_url,
};
use serde_json::json;
use url::Url;

#[test]
fn a_host_name_that_is_too_long_or_ill_formed_is_not_listed() {
    let long_label = format!("{}.example", "a".repeat(64));
    let long_name = format!("{}example", "abcdefghi.".repeat(26));
    for entry in [
        long_label.as_str(),
        long_name.as_str(),
        "docs-.example",
        "-docs.example",
    ] {
        assert!(clean_host_entry(entry).is_err(), "{entry}");
    }
    assert!(clean_host_entry(&format!("{}.example", "a".repeat(63))).is_ok());
}

#[test]
fn an_address_without_a_host_is_never_reached() {
    for name in ["", "."] {
        assert!(
            matches!(classify_name(name), HostClass::Never(_)),
            "{name:?}"
        );
    }
    let url = Url::parse("data:text/plain,x").unwrap();
    assert!(matches!(classify_host(&url), HostClass::Never(_)));
    assert_eq!(host_text(&url), "");
}

#[test]
fn only_the_translation_prefix_itself_is_read_as_carrying_an_ipv4_address() {
    // Close to 64:ff9b::/96, but not it: reserved space, whatever the last
    // bits look like.
    for address in ["[64:1::808:808]", "[64:ff9b:2::808:808]"] {
        let url = Url::parse(&format!("http://{address}/")).unwrap();
        assert!(
            matches!(classify_host(&url), HostClass::Never(_)),
            "{address}"
        );
    }
}

#[test]
fn arguments_that_are_no_object_and_an_empty_header_name_are_refused() {
    let e = parse_call("web.fetch", &json!("https://docs.example")).unwrap_err();
    assert!(e.contains("must be an object"), "{e}");
    let e = parse_call(
        "http.request",
        &json!({"method": "GET", "url": "https://docs.example", "headers": {"": "v"}}),
    )
    .unwrap_err();
    assert!(e.contains("header"), "{e}");
    let e = parse_call(
        "http.request",
        &json!({"method": "GET", "url": "https://docs.example", "headers": {"h".repeat(65): "v"}}),
    )
    .unwrap_err();
    assert!(e.contains("header"), "{e}");
    // No arguments at all is read as none, so the address is what is missing.
    let e = parse_call("web.fetch", &serde_json::Value::Null).unwrap_err();
    assert!(e.contains("url"), "{e}");
}

#[test]
fn a_count_in_range_is_kept_and_a_larger_one_lowered() {
    let call = parse_search(&json!({"query": "words", "count": 3})).unwrap();
    assert_eq!((call.count, call.count_lowered), (3, false));
    let call = parse_search(&json!({"query": "words", "count": 21})).unwrap();
    assert_eq!((call.count, call.count_lowered), (20, true));
}

#[test]
fn a_fetch_from_further_in_is_shown_with_where_it_starts() {
    let call = parse_call(
        "web.fetch",
        &json!({"url": "https://docs.example/a", "offset": 5000}),
    )
    .unwrap();
    assert_eq!(
        shown_json(&call),
        json!({"method": "GET", "url": "https://docs.example/a", "offset": 5000})
    );
}

#[test]
fn a_query_name_that_ends_in_half_an_escape_is_still_masked_when_secret() {
    let url = Url::parse("https://docs.example/?to%6Ben=abc&token%4=def&page%=2").unwrap();
    let shown = shown_url(&url);
    assert!(!shown.contains("abc") && !shown.contains("def"), "{shown}");
    assert!(shown.ends_with("page%=2"), "{shown}");
}

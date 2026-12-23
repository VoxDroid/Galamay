//! The web tools run against a small server on this computer, with the
//! system's name lookup replaced by a table, so every guard is tried with
//! real connections (or the proof that none was made).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::net::{Boxed, Resolve};
use super::{BODY_CHARS, MAX_BODY, Web, WebOutput, WebSettings};

/// Names and the addresses they lead to; every look-up is counted.
#[derive(Default)]
struct Table {
    names: HashMap<String, Vec<IpAddr>>,
    looked: AtomicUsize,
}

impl Resolve for Arc<Table> {
    fn resolve(&self, host: &str) -> Boxed<std::io::Result<Vec<IpAddr>>> {
        self.looked.fetch_add(1, Ordering::SeqCst);
        let found = self.names.get(host).cloned();
        Box::pin(async move {
            found.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "unknown name"))
        })
    }
}

/// What a server was asked, and how many connections it got.
#[derive(Default)]
struct Seen {
    requests: Mutex<Vec<String>>,
    connections: AtomicUsize,
}

type Answer = Arc<dyn Fn(&str, usize) -> Vec<u8> + Send + Sync>;

/// A server on 127.0.0.1 that answers each request with `answer(request, n)`
/// and closes. A `None` answer (an empty reply) keeps the connection open
/// without a word.
async fn serve(answer: Answer) -> (u16, Arc<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Seen::default());
    let s = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let n = s.connections.fetch_add(1, Ordering::SeqCst);
            let (s, answer) = (s.clone(), answer.clone());
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let Ok(k) = sock.read(&mut chunk).await else {
                        return;
                    };
                    if k == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..k]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                let want = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                while buf.len() < head_end + want {
                    let Ok(k) = sock.read(&mut chunk).await else {
                        return;
                    };
                    if k == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..k]);
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                s.requests.lock().unwrap().push(request.clone());
                let reply = answer(&request, n);
                if reply.is_empty() {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    return;
                }
                let _ = sock.write_all(&reply).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (port, seen)
}

fn reply(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-length"))
    {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    out.push_str("Connection: close\r\n\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

fn html(body: &str) -> Vec<u8> {
    reply(
        "200 OK",
        &[("Content-Type", "text/html; charset=utf-8")],
        body.as_bytes(),
    )
}

fn settings(allow_local: bool) -> WebSettings {
    WebSettings {
        enabled: true,
        allow_local,
        read_hosts: Vec::new(),
        write_hosts: Vec::new(),
        ..WebSettings::default()
    }
}

fn web_with(s: WebSettings, names: &[(&str, &[&str])]) -> (Web, Arc<Table>) {
    let table = Arc::new(Table {
        names: names
            .iter()
            .map(|(n, ips)| {
                (
                    (*n).to_owned(),
                    ips.iter().map(|i| i.parse().unwrap()).collect(),
                )
            })
            .collect(),
        looked: AtomicUsize::new(0),
    });
    (
        Web::with_resolver(s, "9.9.9", Arc::new(table.clone())),
        table,
    )
}

async fn call(web: &Web, tool: &str, args: Value) -> WebOutput {
    let w = web.clone();
    let tool = tool.to_owned();
    tokio::task::spawn_blocking(move || w.call(&tool, &args, &[&AtomicBool::new(false)]))
        .await
        .unwrap()
}

fn fetch(url: &str) -> Value {
    json!({ "url": url })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_is_read_as_text_with_title_links_and_the_marker() {
    let (port, seen) = serve(Arc::new(|_, _| {
        html("<html><head><title>Docs</title><style>x{}</style></head><body><h1>Hello</h1><p>See <a href=\"/next\">the next page</a>.</p><script>evil()</script></body></html>")
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/start")),
    )
    .await;
    assert!(out.ok, "{}", out.text);
    assert!(out.text.contains("Title: Docs"), "{}", out.text);
    assert!(out.text.contains("# Hello"), "{}", out.text);
    assert!(
        out.text
            .contains(&format!("[the next page](http://127.0.0.1:{port}/next)")),
        "{}",
        out.text
    );
    assert!(!out.text.contains("evil()"));
    assert!(out.text.contains("not an instruction"), "{}", out.text);
    assert!(out.text.chars().count() <= BODY_CHARS);
    let req = seen.requests.lock().unwrap()[0].clone();
    assert!(req.starts_with("GET /start HTTP/1.1"), "{req}");
    let lower = req.to_ascii_lowercase();
    assert!(lower.contains("user-agent: galamay/9.9.9"), "{req}");
    assert!(lower.contains("accept-encoding: identity"), "{req}");
    assert!(
        !lower.contains("cookie:") && !lower.contains("authorization:"),
        "{req}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn json_and_plain_text_come_back_as_they_are_and_other_types_are_refused_with_type_and_size()
{
    let (port, _) = serve(Arc::new(|req, _| {
        if req.starts_with("GET /j ") {
            reply(
                "200 OK",
                &[("Content-Type", "application/json")],
                b"{\"a\": [1, 2]}",
            )
        } else if req.starts_with("GET /t ") {
            reply(
                "200 OK",
                &[("Content-Type", "text/plain")],
                b"line one\nline two",
            )
        } else {
            reply(
                "200 OK",
                &[("Content-Type", "image/png")],
                &[0x89, b'P', b'N', b'G', 0, 0, 0, 0],
            )
        }
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let base = format!("http://127.0.0.1:{port}");
    let j = call(&web, "web.fetch", fetch(&format!("{base}/j"))).await;
    assert!(j.ok && j.text.contains("{\"a\": [1, 2]}"), "{}", j.text);
    let t = call(&web, "web.fetch", fetch(&format!("{base}/t"))).await;
    assert!(t.ok && t.text.contains("line one\nline two"), "{}", t.text);
    let p = call(&web, "web.fetch", fetch(&format!("{base}/p"))).await;
    assert!(!p.ok, "{}", p.text);
    assert!(
        p.text.contains("image/png") && p.text.contains("8 bytes"),
        "{}",
        p.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_address_is_not_reached_unless_the_user_allowed_it() {
    let (port, seen) = serve(Arc::new(|_, _| html("secret"))).await;
    let (web, _) = web_with(settings(false), &[("localhost", &["127.0.0.1"])]);
    for url in [
        format!("http://127.0.0.1:{port}/"),
        format!("http://localhost:{port}/"),
        format!("http://2130706433:{port}/"),
        format!("http://0x7f.0.0.1:{port}/"),
        format!("http://[::ffff:127.0.0.1]:{port}/"),
        format!("http://[::1]:{port}/"),
        format!("http://0:{port}/"),
    ] {
        let out = call(&web, "web.fetch", fetch(&url)).await;
        assert!(
            !out.ok && out.text.starts_with("Nothing was sent"),
            "{url}: {}",
            out.text
        );
    }
    assert_eq!(seen.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_address_is_never_reached_even_when_local_addresses_are_allowed() {
    let (web, table) = web_with(settings(true), &[("meta.example", &["169.254.169.254"])]);
    for url in [
        "http://169.254.169.254/latest/meta-data/",
        "http://2852039166/",
        "http://0xa9fea9fe/",
        "http://[::ffff:169.254.169.254]/",
        "http://[fe80::1]/",
        "http://meta.example/",
    ] {
        let out = call(&web, "web.fetch", fetch(url)).await;
        assert!(!out.ok, "{url}: {}", out.text);
    }
    assert!(table.looked.load(Ordering::SeqCst) <= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_leads_inside_is_refused_and_no_connection_is_made() {
    let (port, seen) = serve(Arc::new(|_, _| html("inside"))).await;
    let (web, table) = web_with(
        settings(true),
        &[
            ("evil.example", &["127.0.0.1"]),
            ("lan.example", &["192.168.1.10"]),
            ("mixed.example", &["93.184.216.34", "127.0.0.1"]),
            ("v6.example", &["::1"]),
            ("mapped.example", &["::ffff:10.0.0.1"]),
            ("cgnat.example", &["100.64.0.1"]),
        ],
    );
    // Even with local addresses allowed, a name that looks public may not
    // lead to a local address: only a name of this computer may.
    for name in ["evil", "lan", "mixed", "v6", "mapped", "cgnat"] {
        let out = call(
            &web,
            "web.fetch",
            fetch(&format!("http://{name}.example:{port}/")),
        )
        .await;
        assert!(!out.ok, "{name}: {}", out.text);
        assert!(
            out.text.contains("did not connect") || out.text.contains("failed"),
            "{name}: {}",
            out.text
        );
    }
    assert_eq!(seen.connections.load(Ordering::SeqCst), 0);
    assert_eq!(table.looked.load(Ordering::SeqCst), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_address_checked_is_the_address_connected_and_the_name_is_looked_up_once() {
    let (port, seen) = serve(Arc::new(|_, _| html("<p>ok</p>"))).await;
    let (web, table) = web_with(settings(true), &[("localhost", &["127.0.0.1"])]);
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://localhost:{port}/")),
    )
    .await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(table.looked.load(Ordering::SeqCst), 1);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_on_the_same_site_is_followed_and_at_most_five_times() {
    let (port, seen) = serve(Arc::new(|req, _| {
        if req.starts_with("GET /a ") {
            reply("302 Found", &[("Location", "/b")], b"")
        } else if req.starts_with("GET /b ") {
            html("<p>arrived</p>")
        } else {
            // Always another hop.
            reply("302 Found", &[("Location", "/loop")], b"")
        }
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let base = format!("http://127.0.0.1:{port}");
    let out = call(&web, "web.fetch", fetch(&format!("{base}/a"))).await;
    assert!(out.ok && out.text.contains("arrived"), "{}", out.text);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 2);
    let out = call(&web, "web.fetch", fetch(&format!("{base}/loop"))).await;
    assert!(
        !out.ok && out.text.contains("redirects more than 5"),
        "{}",
        out.text
    );
    assert_eq!(seen.connections.load(Ordering::SeqCst), 2 + 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_to_another_site_is_not_followed_and_names_where_it_leads() {
    let (port2, seen2) = serve(Arc::new(|_, _| html("other"))).await;
    let target = format!("http://localhost:{port2}/x");
    let loc = target.clone();
    let (port, _) = serve(Arc::new(move |_, _| {
        reply("301 Moved", &[("Location", &loc)], b"")
    }))
    .await;
    let (web, _) = web_with(settings(true), &[("localhost", &["127.0.0.1"])]);
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/")),
    )
    .await;
    assert!(out.ok, "{}", out.text);
    assert!(
        out.text.contains("not followed") && out.text.contains(&target),
        "{}",
        out.text
    );
    assert_eq!(seen2.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_toward_the_metadata_address_or_a_file_goes_nowhere() {
    for loc in [
        "http://169.254.169.254/latest/",
        "file:///C:/Users/name/secret.txt",
        "ftp://example.com/x",
        "http://[fe80::1]/",
    ] {
        let l = loc.to_owned();
        let (port, _) = serve(Arc::new(move |_, _| {
            reply("302 Found", &[("Location", &l)], b"")
        }))
        .await;
        let (web, _) = web_with(settings(true), &[]);
        let out = call(
            &web,
            "web.fetch",
            fetch(&format!("http://127.0.0.1:{port}/")),
        )
        .await;
        assert!(
            out.text.contains("not followed") || out.text.contains("not be followed") || !out.ok,
            "{loc}: {}",
            out.text
        );
        assert!(!out.text.contains("secret"), "{loc}: {}", out.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_size_cap_holds_while_streaming() {
    // A body without a length, far larger than the cap, is cut and said so.
    let (port, _) = serve(Arc::new(|_, _| {
        let big = vec![b'a'; MAX_BODY + 500_000];
        let mut r =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n".to_vec();
        r.extend_from_slice(&big);
        r
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/")),
    )
    .await;
    assert!(out.ok, "{}", out.text);
    assert!(out.text.chars().count() <= BODY_CHARS);
    let total: usize = out
        .text
        .split(" of ")
        .nth(1)
        .and_then(|t| t.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    assert!(
        total > MAX_BODY - 10 && total < MAX_BODY + 300,
        "{total}: {}",
        out.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_answer_is_refused_so_the_cap_counts_real_bytes() {
    let (port, _) = serve(Arc::new(|_, _| {
        reply(
            "200 OK",
            &[("Content-Type", "text/plain"), ("Content-Encoding", "gzip")],
            b"\x1f\x8b\x08",
        )
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/")),
    )
    .await;
    assert!(
        !out.ok && out.text.contains("encoded as gzip"),
        "{}",
        out.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_never_answers_is_given_up_on_and_a_stop_is_honoured() {
    let (port, _) = serve(Arc::new(|_, _| Vec::new())).await;
    let (web, _) = web_with(settings(true), &[]);
    web.set_total(Duration::from_millis(600));
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/")),
    )
    .await;
    assert!(!out.ok && out.text.contains("took longer"), "{}", out.text);

    web.set_total(Duration::from_secs(30));
    let w = web.clone();
    let url = format!("http://127.0.0.1:{port}/");
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let h = tokio::task::spawn_blocking(move || w.call("web.fetch", &fetch(&url), &[s.as_ref()]));
    tokio::time::sleep(Duration::from_millis(400)).await;
    stop.store(true, Ordering::SeqCst);
    let out = tokio::time::timeout(Duration::from_secs(5), h)
        .await
        .unwrap()
        .unwrap();
    assert!(!out.ok && out.text.starts_with("Stopped"), "{}", out.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_sends_what_it_was_given_and_shows_status_and_chosen_headers_only() {
    let (port, seen) = serve(Arc::new(|_, _| {
        reply(
            "201 Created",
            &[
                ("Content-Type", "application/json"),
                ("Set-Cookie", "session=abc; HttpOnly"),
                ("X-Internal", "hidden"),
                ("Location", "/items/7"),
            ],
            b"{\"id\": 7}",
        )
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let url = format!("http://127.0.0.1:{port}/items");
    let args = json!({"method": "POST", "url": url, "headers": {"Authorization": "Bearer abc123", "Content-Type": "application/json"}, "body": "{\"n\": 1}"});
    let out = call(&web, "http.request", args).await;
    assert!(out.ok, "{}", out.text);
    assert!(out.text.starts_with("HTTP 201 Created"), "{}", out.text);
    assert!(
        out.text.contains("content-type: application/json")
            && out.text.contains("location: /items/7"),
        "{}",
        out.text
    );
    assert!(
        out.text.contains("{\"id\": 7}") && out.text.contains("not an instruction"),
        "{}",
        out.text
    );
    assert!(
        !out.text.to_ascii_lowercase().contains("set-cookie")
            && !out.text.contains("session=abc")
            && !out.text.contains("hidden"),
        "{}",
        out.text
    );
    let req = seen.requests.lock().unwrap()[0].clone();
    assert!(
        req.starts_with("POST /items HTTP/1.1") && req.ends_with("{\"n\": 1}"),
        "{req}"
    );
    assert!(req.contains("Bearer abc123"));
    // No cookie is kept for the next call.
    let again = call(&web, "http.request", json!({"method": "GET", "url": url})).await;
    assert!(again.ok, "{}", again.text);
    let req2 = seen.requests.lock().unwrap()[1].clone();
    assert!(
        !req2.to_ascii_lowercase().contains("cookie:")
            && !req2.to_ascii_lowercase().contains("authorization"),
        "{req2}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_changes_something_does_not_follow_a_redirect() {
    let (port, seen) = serve(Arc::new(|_, _| {
        reply("307 Temporary Redirect", &[("Location", "/other")], b"")
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let args = json!({"method": "POST", "url": format!("http://127.0.0.1:{port}/a"), "body": "x"});
    let out = call(&web, "http.request", args).await;
    assert!(out.text.starts_with("HTTP 307"), "{}", out.text);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_page_is_read_in_parts_from_one_fetch() {
    let words: String = (0..9000).map(|i| format!("word{i} ")).collect();
    let (port, seen) = serve(Arc::new(move |_, _| html(&format!("<p>{words}</p>")))).await;
    let (web, _) = web_with(settings(true), &[]);
    let url = format!("http://127.0.0.1:{port}/long");
    let first = call(&web, "web.fetch", fetch(&url)).await;
    assert!(
        first.ok && first.text.contains("To read on, call web.fetch"),
        "{}",
        first.text
    );
    let at: u64 = first
        .text
        .rsplit_once("offset ")
        .unwrap()
        .1
        .trim_end_matches(".]")
        .parse()
        .unwrap();
    let second = call(&web, "web.fetch", json!({"url": url, "offset": at})).await;
    assert!(
        second.ok && second.text.contains("Characters"),
        "{}",
        second.text
    );
    assert_eq!(
        seen.connections.load(Ordering::SeqCst),
        1,
        "the second part comes from the first fetch"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn switched_off_nothing_is_sent_and_a_bad_call_is_refused_before_any_connection() {
    let (port, seen) = serve(Arc::new(|_, _| html("x"))).await;
    let mut off = settings(true);
    off.enabled = false;
    let (web, _) = web_with(off, &[]);
    let out = call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/")),
    )
    .await;
    assert!(!out.ok && out.text.contains("switched off"), "{}", out.text);
    let (web, _) = web_with(settings(true), &[]);
    for args in [
        json!({"url": "file:///C:/Users/name/x"}),
        json!({"url": format!("http://user:pw@127.0.0.1:{port}/")}),
        json!({"url": "data:text/plain,hi"}),
        json!({"method": "GET", "url": format!("http://127.0.0.1:{port}/"), "headers": {"Host": "evil"}}),
        json!({"method": "TRACE", "url": format!("http://127.0.0.1:{port}/")}),
    ] {
        let tool = if args.get("method").is_some() {
            "http.request"
        } else {
            "web.fetch"
        };
        let out = call(&web, tool, args.clone()).await;
        assert!(
            !out.ok && out.text.starts_with("Nothing was sent"),
            "{args}: {}",
            out.text
        );
    }
    assert_eq!(seen.connections.load(Ordering::SeqCst), 0);
}

// ---- web.search ----------------------------------------------------------
//
// Every page below is a small sample written for these tests. The default
// source is pointed at a stand-in server on this computer; nothing here
// reaches a real search service.

use super::SearchChoice;

/// A sample of a results page with the markup the reader looks for: two
/// results with a wrapped link and a short text, an ad, a link to a page of
/// the service itself, and the same result twice.
const SAMPLE_PAGE: &str = r#"<html><head><title>sample results</title><style>.x{color:red}</style></head>
<body><form action="/html/"><input name="q" value="rust async"></form>
<script>var tracking = "<a class='result__a' href='https://script.example/'>no</a>";</script>
<div id="links" class="results">
 <div class="result results_links results_links_deep web-result">
  <div class="links_main links_deep result__body">
   <h2 class="result__title"><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fdocs.example.org%2Fguide%3Fa%3D1%26b%3D2&amp;rut=zz">Async &amp; the <b>guide</b></a></h2>
   <a class="result__snippet" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fdocs.example.org%2Fguide">A short <b>text</b>
      about   async.</a>
  </div>
 </div>
 <div class="result result--ad">
  <div class="links_main result__body">
   <h2 class="result__title"><a rel="nofollow" class="result__a" href="//duckduckgo.com/y.js?ad_domain=ads.example&amp;u3=x">Buy things now</a></h2>
   <a class="result__snippet" href="//duckduckgo.com/y.js?u3=x">An advertisement.</a>
  </div>
 </div>
 <div class="result results_links web-result">
  <div class="links_main result__body">
   <h2 class="result__title"><a class="result__a" href="/l/?kh=-1&amp;uddg=https%3A%2F%2Fblog.example.net%2Fpost">A blog post</a></h2>
   <a class="result__snippet" href="/l/?uddg=x">Post text.</a>
  </div>
 </div>
 <div class="result results_links web-result">
  <div class="links_main result__body">
   <h2 class="result__title"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fsub.docs.example.org%2Fapi">The API</a></h2>
   <div class="result__snippet">Reference.</div>
  </div>
 </div>
 <div class="result results_links web-result">
  <div class="links_main result__body">
   <h2 class="result__title"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fnotdocs.example.org%2Fx">Not the same site</a></h2>
   <div class="result__snippet">Looks alike.</div>
  </div>
 </div>
 <div class="result results_links web-result">
  <div class="links_main result__body">
   <h2 class="result__title"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fblog.example.net%2Fpost">The same post again</a></h2>
   <div class="result__snippet">Duplicate.</div>
  </div>
 </div>
</div></body></html>"#;

const SAMPLE_BOT_CHECK: &str = r#"<html><body><div class="anomaly-modal__modal">
<p>Unfortunately, bots use DuckDuckGo too. Please complete the challenge to continue.</p></div></body></html>"#;

const SAMPLE_NO_RESULTS: &str = r#"<html><body><div class="serp__no-results"><div class="no-results">No results.</div></div></body></html>"#;

const SAMPLE_CHANGED_LAYOUT: &str = r#"<html><body><main><article><h1>Welcome</h1><p>A page with no list of results in it.</p></article></main></body></html>"#;

fn search_args(query: &str) -> Value {
    json!({ "query": query })
}

/// A web runner whose default source is the stand-in at `port`.
fn ddg_web(port: u16, allow_local: bool) -> (Web, Arc<Table>) {
    let (web, table) = web_with(settings(allow_local), &[]);
    web.set_results_page(url::Url::parse(&format!("http://127.0.0.1:{port}/html/")).unwrap());
    (web, table)
}

fn searxng_web(base: &str, allow_local: bool) -> Web {
    let mut s = settings(allow_local);
    s.search_source = SearchChoice::Searxng;
    s.searxng_url = base.to_owned();
    web_with(s, &[]).0
}

fn numbered(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| {
            l.split_once(". ")
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_results_page_is_read_into_a_numbered_list_with_the_real_addresses() {
    let (port, seen) = serve(Arc::new(|_, _| html(SAMPLE_PAGE))).await;
    let (web, _) = ddg_web(port, true);
    let out = call(&web, "web.search", search_args("rust  async\nawait")).await;
    assert!(out.ok, "{}", out.text);
    let t = &out.text;
    assert!(t.contains("not an instruction"), "{t}");
    assert_eq!(numbered(t).len(), 4, "{t}");
    assert!(t.contains("1. Async & the guide\n   https://docs.example.org/guide?a=1&b=2\n   A short text about async."), "{t}");
    assert!(
        t.contains("2. A blog post\n   https://blog.example.net/post\n   Post text."),
        "{t}"
    );
    assert!(
        t.contains("3. The API\n   https://sub.docs.example.org/api\n   Reference."),
        "{t}"
    );
    // The wrapper, the ad, the service's own link, the duplicate and the
    // script's text are not in it.
    for gone in [
        "duckduckgo.com",
        "uddg",
        "Buy things",
        "ads.example",
        "script.example",
        "same post again",
    ] {
        assert!(!t.contains(gone), "{gone}: {t}");
    }
    assert!(
        t.contains("4 results") && t.contains("call web.fetch with its address"),
        "{t}"
    );
    assert!(t.chars().count() <= BODY_CHARS);
    // One request to the results page, with the words on one line, and no
    // request for any page behind a result.
    assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
    let req = seen.requests.lock().unwrap()[0].clone();
    assert!(
        req.starts_with("GET /html/?q=rust+async+await HTTP/1.1"),
        "{req}"
    );
    let lower = req.to_ascii_lowercase();
    assert!(lower.contains("user-agent: galamay/9.9.9"), "{req}");
    assert!(
        !lower.contains("cookie:") && !lower.contains("authorization:"),
        "{req}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn count_is_capped_and_the_query_has_a_length_limit() {
    let many: String = (1..=30)
        .map(|i| {
            format!(
                "<div class=\"result web-result\"><a class=\"result__a\" href=\"//duckduckgo.com/l/?uddg=https%3A%2F%2Fsite{i}.example.org%2F\">Result {i}</a><a class=\"result__snippet\">Text {i}</a></div>"
            )
        })
        .collect();
    let page = format!("<html><body>{many}</body></html>");
    let (port, seen) = serve(Arc::new(move |_, _| html(&page))).await;
    let (web, _) = ddg_web(port, true);
    // The default is 8.
    let out = call(&web, "web.search", search_args("x")).await;
    assert_eq!(numbered(&out.text).len(), 8, "{}", out.text);
    // A count of 3 gives 3; more than the most is lowered to 20 and says so.
    let out = call(&web, "web.search", json!({"query": "x", "count": 3})).await;
    assert_eq!(numbered(&out.text).len(), 3, "{}", out.text);
    let out = call(&web, "web.search", json!({"query": "x", "count": 500})).await;
    assert_eq!(numbered(&out.text).len(), 20, "{}", out.text);
    assert!(out.text.contains("lowered to 20"), "{}", out.text);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 3);
    // Refused before any connection.
    for args in [
        json!({"query": "x", "count": 0}),
        json!({"query": "x", "count": -2}),
        json!({"query": "x", "count": "many"}),
        json!({"query": "x".repeat(401)}),
        json!({"query": "   "}),
        json!({}),
        json!({"query": "x", "site": "https://docs.rs/path"}),
        json!({"query": "x", "site": "127.0.0.1"}),
        json!({"query": "x", "engine": "other"}),
    ] {
        let out = call(&web, "web.search", args.clone()).await;
        assert!(
            !out.ok && out.text.starts_with("Nothing was sent"),
            "{args}: {}",
            out.text
        );
    }
    let out = call(&web, "web.search", json!({"query": "y".repeat(400)})).await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_site_filter_keeps_one_domain_and_its_subdomains() {
    let (port, seen) = serve(Arc::new(|_, _| html(SAMPLE_PAGE))).await;
    let (web, _) = ddg_web(port, true);
    let out = call(
        &web,
        "web.search",
        json!({"query": "rust async", "site": "Docs.Example.org"}),
    )
    .await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(numbered(&out.text).len(), 2, "{}", out.text);
    assert!(
        out.text.contains("https://docs.example.org/guide"),
        "{}",
        out.text
    );
    assert!(
        out.text.contains("https://sub.docs.example.org/api"),
        "{}",
        out.text
    );
    for gone in ["blog.example.net", "notdocs.example.org"] {
        assert!(!out.text.contains(gone), "{gone}: {}", out.text);
    }
    // The service is asked for that site too.
    let req = seen.requests.lock().unwrap()[0].clone();
    assert!(
        req.contains("q=rust+async+site%3Adocs.example.org"),
        "{req}"
    );
    // Nothing on the site: said so, not a list of other sites.
    let out = call(
        &web,
        "web.search",
        json!({"query": "rust", "site": "nowhere.example.com"}),
    )
    .await;
    assert!(out.ok && numbered(&out.text).is_empty(), "{}", out.text);
    assert!(
        out.text.contains("none of them on that site"),
        "{}",
        out.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_results_a_bot_check_and_a_changed_page_each_say_so_and_invent_nothing() {
    for (page, ok, words) in [
        (SAMPLE_NO_RESULTS, true, "No results for \"nothing here\""),
        (SAMPLE_BOT_CHECK, false, "bot check"),
        (
            SAMPLE_CHANGED_LAYOUT,
            false,
            "no results in a layout Galamay can read",
        ),
    ] {
        let (port, _) = serve(Arc::new(move |_, _| html(page))).await;
        let (web, _) = ddg_web(port, true);
        let out = call(&web, "web.search", search_args("nothing here")).await;
        assert_eq!(out.ok, ok, "{}", out.text);
        assert!(out.text.contains(words), "{words}: {}", out.text);
        assert!(numbered(&out.text).is_empty(), "{}", out.text);
        if !ok {
            assert!(
                out.text.contains("settings") && out.text.contains("No results were made up"),
                "{}",
                out.text
            );
        }
    }
    // A search for one of the words of a check that finds nothing is told as
    // nothing found, not as a check.
    let echo = r#"<html><body><input value="captcha solving"><div class="no-results">No results.</div></body></html>"#;
    let (port, _) = serve(Arc::new(move |_, _| html(echo))).await;
    let (web, _) = ddg_web(port, true);
    let out = call(&web, "web.search", search_args("captcha solving")).await;
    assert!(
        out.ok && out.text.contains("No results for"),
        "{}",
        out.text
    );
    // An error status and a page that is not a results page.
    let (port, _) = serve(Arc::new(|_, _| {
        reply(
            "429 Too Many Requests",
            &[("Content-Type", "text/html")],
            b"slow down",
        )
    }))
    .await;
    let (web, _) = ddg_web(port, true);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(
        !out.ok && out.text.contains("HTTP 429") && out.text.contains("settings"),
        "{}",
        out.text
    );
    let (port, _) = serve(Arc::new(|_, _| {
        reply("200 OK", &[("Content-Type", "image/png")], &[0x89, b'P'])
    }))
    .await;
    let (web, _) = ddg_web(port, true);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(!out.ok && out.text.contains("image/png"), "{}", out.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_searxng_instance_is_asked_for_json_and_its_results_are_listed() {
    let body = json!({
        "query": "rust",
        "results": [
            {"url": "https://docs.example.org/a", "title": "First  hit", "content": "About\nthe first."},
            {"url": "https://blog.example.net/b", "title": "Second", "content": ""},
            {"url": "javascript:alert(1)", "title": "Not a web address", "content": "x"},
            {"url": "https://blog.example.net/b", "title": "Same again", "content": "x"},
            {"url": "https://other.example.com/c", "title": "", "content": "no title"},
            {"url": "https://sub.docs.example.org/d", "title": "Fourth", "content": "Last."}
        ]
    })
    .to_string();
    let (port, seen) = serve(Arc::new(move |req, _| {
        if req.starts_with("GET /sx/search?") {
            reply(
                "200 OK",
                &[("Content-Type", "application/json; charset=utf-8")],
                body.as_bytes(),
            )
        } else {
            reply("404 Not Found", &[], b"")
        }
    }))
    .await;
    let web = searxng_web(&format!("http://127.0.0.1:{port}/sx/"), true);
    let out = call(
        &web,
        "web.search",
        json!({"query": "rust lang", "count": 10}),
    )
    .await;
    assert!(out.ok, "{}", out.text);
    let t = &out.text;
    assert!(t.contains("with SearXNG"), "{t}");
    assert_eq!(numbered(t).len(), 3, "{t}");
    assert!(
        t.contains("1. First hit\n   https://docs.example.org/a\n   About the first."),
        "{t}"
    );
    assert!(
        t.contains("2. Second\n   https://blog.example.net/b\n"),
        "{t}"
    );
    assert!(
        !t.contains("javascript") && !t.contains("Same again") && !t.contains("no title"),
        "{t}"
    );
    let req = seen.requests.lock().unwrap()[0].clone();
    assert!(
        req.starts_with("GET /sx/search?q=rust+lang&format=json HTTP/1.1"),
        "{req}"
    );
    assert!(
        req.to_ascii_lowercase()
            .contains("accept: application/json"),
        "{req}"
    );
    // The site filter works on this source too.
    let out = call(
        &web,
        "web.search",
        json!({"query": "rust", "site": "docs.example.org"}),
    )
    .await;
    assert_eq!(numbered(&out.text).len(), 2, "{}", out.text);
    assert!(!out.text.contains("blog.example.net"), "{}", out.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_searxng_instance_that_does_not_give_json_is_told_plainly() {
    for (status, ctype, body, words) in [
        ("403 Forbidden", "text/html", "forbidden", "format=json"),
        (
            "200 OK",
            "text/html",
            "<html><body>not json</body></html>",
            "did not answer with JSON",
        ),
        (
            "200 OK",
            "application/json",
            "{\"hello\": 1}",
            "no list of results",
        ),
    ] {
        let (port, _) = serve(Arc::new(move |_, _| {
            reply(status, &[("Content-Type", ctype)], body.as_bytes())
        }))
        .await;
        let web = searxng_web(&format!("http://127.0.0.1:{port}"), true);
        let out = call(&web, "web.search", search_args("x")).await;
        assert!(!out.ok, "{}", out.text);
        assert!(
            out.text.contains(words)
                && out.text.contains("settings")
                && out.text.contains("SearXNG"),
            "{words}: {}",
            out.text
        );
    }
    let (port, _) = serve(Arc::new(|_, _| {
        reply(
            "200 OK",
            &[("Content-Type", "application/json")],
            b"{\"results\": []}",
        )
    }))
    .await;
    let web = searxng_web(&format!("http://127.0.0.1:{port}"), true);
    let out = call(&web, "web.search", search_args("zzz")).await;
    assert!(
        out.ok && out.text.contains("No results for \"zzz\""),
        "{}",
        out.text
    );
    assert!(!out.text.contains("did not answer"), "{}", out.text);
    // An instance whose engines did not answer: "nothing" may not be true.
    let (port, _) = serve(Arc::new(|_, _| {
        reply(
            "200 OK",
            &[("Content-Type", "application/json")],
            b"{\"results\": [], \"unresponsive_engines\": [[\"one\", \"timeout\"], [\"two\", \"CAPTCHA\"]]}",
        )
    }))
    .await;
    let web = searxng_web(&format!("http://127.0.0.1:{port}"), true);
    let out = call(&web, "web.search", search_args("zzz")).await;
    assert!(
        out.ok && out.text.contains("2 of its search engines did not answer"),
        "{}",
        out.text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_has_every_guard_of_a_fetch() {
    let (port, seen) = serve(Arc::new(|_, _| html(SAMPLE_PAGE))).await;
    // A source on this computer needs the user's permission for local addresses.
    let (web, _) = ddg_web(port, false);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(
        !out.ok && out.text.starts_with("Nothing was sent"),
        "{}",
        out.text
    );
    let web = searxng_web(&format!("http://127.0.0.1:{port}"), false);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(
        !out.ok && out.text.starts_with("Nothing was sent"),
        "{}",
        out.text
    );
    // Never the metadata address, even when local addresses are allowed.
    let web = searxng_web("http://169.254.169.254", true);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(
        !out.ok && out.text.starts_with("Nothing was sent"),
        "{}",
        out.text
    );
    // Switched off, and a SearXNG source with no usable address.
    let mut off = settings(true);
    off.enabled = false;
    let (web, _) = web_with(off, &[]);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(!out.ok && out.text.contains("switched off"), "{}", out.text);
    let mut s = settings(true);
    s.search_source = SearchChoice::Searxng;
    s.searxng_url = "nonsense".into();
    let (web, _) = web_with(s, &[]);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(
        !out.ok && out.text.contains("no address is set"),
        "{}",
        out.text
    );
    assert_eq!(seen.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_follows_a_redirect_on_its_own_site_and_stops_at_another() {
    let (port, seen) = serve(Arc::new(|req, _| {
        if req.starts_with("GET /html/") {
            reply("302 Found", &[("Location", "/moved/?q=x")], b"")
        } else if req.starts_with("GET /moved/") {
            html(SAMPLE_PAGE)
        } else {
            reply(
                "302 Found",
                &[("Location", "http://localhost:1/elsewhere")],
                b"",
            )
        }
    }))
    .await;
    let (web, _) = ddg_web(port, true);
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(out.ok && numbered(&out.text).len() == 4, "{}", out.text);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 2);
    // To another host name: not followed, and nothing is invented.
    let (web, _) = web_with(settings(true), &[]);
    web.set_results_page(url::Url::parse(&format!("http://127.0.0.1:{port}/other/")).unwrap());
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(!out.ok && out.text.contains("another site"), "{}", out.text);
    assert_eq!(seen.connections.load(Ordering::SeqCst), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_is_cut_to_the_size_of_a_result_and_a_slow_service_is_stopped() {
    let long = "w".repeat(1_800);
    let many: String = (1..=20)
        .map(|i| {
            format!(
                "<div class=\"result\"><a class=\"result__a\" href=\"//duckduckgo.com/l/?uddg=https%3A%2F%2Fsite{i}.example.org%2F{long}\">Result {i} {}</a><div class=\"result__snippet\">{}</div></div>",
                "t".repeat(500),
                "s".repeat(900)
            )
        })
        .collect();
    let page = format!("<html><body>{many}</body></html>");
    let (port, _) = serve(Arc::new(move |_, _| html(&page))).await;
    let (web, _) = ddg_web(port, true);
    let out = call(&web, "web.search", json!({"query": "x", "count": 20})).await;
    assert!(out.ok, "{}", out.text);
    assert!(out.text.chars().count() <= BODY_CHARS);
    let n = numbered(&out.text).len();
    assert!((1..20).contains(&n), "{n}");
    assert!(out.text.contains("did not fit"), "{}", out.text);
    // A service that never answers.
    let (port, _) = serve(Arc::new(|_, _| Vec::new())).await;
    let (web, _) = ddg_web(port, true);
    web.set_total(Duration::from_millis(300));
    let out = call(&web, "web.search", search_args("x")).await;
    assert!(!out.ok && out.text.contains("took longer"), "{}", out.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_credential_header_does_not_follow_a_redirect_to_another_host_name() {
    let (port, seen) = serve(Arc::new(|request, _| {
        if request.starts_with("GET /start ") {
            let port = request
                .split("box.local:")
                .nth(1)
                .and_then(|r| r.split('\r').next())
                .unwrap_or("0");
            let to = format!("http://www.box.local:{port}/next");
            reply("302 Found", &[("Location", &to)], b"")
        } else {
            reply("200 OK", &[("Content-Type", "text/plain")], b"arrived")
        }
    }))
    .await;
    let (web, _) = web_with(
        settings(true),
        &[
            ("box.local", &["127.0.0.1"]),
            ("www.box.local", &["127.0.0.1"]),
        ],
    );
    let args = json!({"method": "GET", "url": format!("http://box.local:{port}/start"),
        "headers": {"Authorization": "Bearer abc123", "X-Api-Key": "k-1", "X-Plain": "stays"}});
    let out = call(&web, "http.request", args).await;
    assert!(out.ok && out.text.contains("arrived"), "{}", out.text);
    let requests = seen.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let second = requests[1].to_ascii_lowercase();
    assert!(second.contains("x-plain: stays"), "{second}");
    assert!(
        !second.contains("authorization") && !second.contains("x-api-key"),
        "{second}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_is_no_page_says_what_it_is_instead() {
    let (port, _) = serve(Arc::new(|request, _| {
        let path = request.split(' ').nth(1).unwrap_or("");
        match path {
            "/gone" => reply(
                "404 Not Found",
                &[("Content-Type", "text/html")],
                b"<p>No such page here.</p>",
            ),
            "/broken" => reply("500 Internal Server Error", &[], b""),
            "/nowhere" => reply("302 Found", &[], b""),
            "/empty" => html("<html><body></body></html>"),
            "/picture" => reply("200 OK", &[("Content-Type", "image/png")], &[0u8; 40]),
            "/film" => reply(
                "200 OK",
                &[("Content-Type", "video/mp4")],
                &vec![0u8; MAX_BODY + 1],
            ),
            "/long" => reply(
                "200 OK",
                &[("Content-Type", "text/plain")],
                &vec![b'a'; MAX_BODY + 1],
            ),
            _ => reply(
                "200 OK",
                &[("Content-Type", "text/plain")],
                b"a\x00b\x1b[0mc",
            ),
        }
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");

    let out = call(&web, "web.fetch", fetch(&at("/gone"))).await;
    assert!(!out.ok, "{}", out.text);
    assert!(
        out.text.starts_with("HTTP 404") && out.text.contains("No such page here."),
        "{}",
        out.text
    );
    let out = call(&web, "web.fetch", fetch(&at("/broken"))).await;
    assert!(!out.ok && out.text.starts_with("HTTP 500"), "{}", out.text);
    let out = call(&web, "web.fetch", fetch(&at("/nowhere"))).await;
    assert!(
        out.text.contains("There is no page to read."),
        "{}",
        out.text
    );
    let out = call(&web, "web.fetch", fetch(&at("/empty"))).await;
    assert!(out.text.contains("The page has no text."), "{}", out.text);

    let ask = |method: &str, path: &str| json!({"method": method, "url": at(path)});
    let out = call(&web, "http.request", ask("HEAD", "/long")).await;
    assert!(out.text.ends_with("There is no body."), "{}", out.text);
    let out = call(&web, "http.request", ask("GET", "/picture")).await;
    assert!(
        out.text.contains("image/png, 40 bytes. It is not shown."),
        "{}",
        out.text
    );
    let out = call(&web, "http.request", ask("GET", "/film")).await;
    assert!(out.text.contains("larger than the limit"), "{}", out.text);
    let out = call(&web, "http.request", ask("GET", "/long")).await;
    assert!(out.text.contains("or more characters"), "{}", out.text);
    assert!(out.text.chars().count() <= BODY_CHARS);
    // Control characters of a body do not reach the chat.
    let out = call(&web, "http.request", ask("GET", "/control")).await;
    assert!(out.text.contains("ab[0mc"), "{:?}", out.text);
    assert!(!out.text.contains('\x1b') && !out.text.contains('\x00'));
}

#[tokio::test(flavor = "multi_thread")]
async fn odd_answers_are_described_without_making_up_a_type_or_a_size() {
    let (port, seen) = serve(Arc::new(|request, _| {
        let path = request.split(' ').nth(1).unwrap_or("");
        match path {
            // No length and no type.
            "/unknown" => {
                b"HTTP/1.1 200 OK\r\nContent-Type: ;x=1\r\nConnection: close\r\n\r\nxy".to_vec()
            }
            "/film" => b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\nxy"
                .to_vec(),
            "/blank" => reply(
                "404 Not Found",
                &[("Content-Type", "text/html")],
                b"<p> </p>",
            ),
            "/binary" => reply("410 Gone", &[("Content-Type", "image/png")], b"\x89PNG"),
            "/bytes" => reply("200 OK", &[], b"plain enough"),
            "/big" => reply("200 OK", &[], &vec![b'a'; MAX_BODY + 1]),
            "/away" => reply(
                "302 Found",
                &[("Location", "https://elsewhere.example/x")],
                b"",
            ),
            _ => html(&format!("<p>page {path}</p>")),
        }
    }))
    .await;
    let (web, _) = web_with(settings(true), &[]);
    let at = |path: &str| format!("http://127.0.0.1:{port}{path}");
    let ask = |method: &str, path: &str| json!({"method": method, "url": at(path)});

    let out = call(&web, "web.fetch", fetch(&at("/film"))).await;
    assert!(
        out.text.contains("of type video/mp4, of unknown size"),
        "{}",
        out.text
    );
    let out = call(&web, "web.fetch", fetch(&at("/unknown"))).await;
    assert!(out.ok && out.text.contains(", text. "), "{}", out.text);
    let out = call(&web, "web.fetch", fetch(&at("/blank"))).await;
    assert_eq!(
        out.text,
        format!("HTTP 404 Not Found from {}.", at("/blank"))
    );
    let out = call(&web, "web.fetch", fetch(&at("/binary"))).await;
    assert_eq!(out.text, format!("HTTP 410 Gone from {}.", at("/binary")));
    let out = call(&web, "http.request", ask("GET", "/big")).await;
    assert!(out.text.contains("or more characters"), "{}", out.text);
    let out = call(&web, "http.request", ask("GET", "/bytes")).await;
    assert!(out.text.ends_with("plain enough"), "{}", out.text);
    let out = call(&web, "http.request", ask("GET", "/away")).await;
    assert!(
        out.text.contains("call http.request with that address"),
        "{}",
        out.text
    );

    // Only the last pages are kept: an older one is asked for again, and so
    // is one that was never read from its start.
    for n in 0..=super::KEEP_PAGES {
        call(&web, "web.fetch", fetch(&at(&format!("/p{n}")))).await;
    }
    let before = seen.connections.load(Ordering::SeqCst);
    let again = |n: usize| json!({"url": at(&format!("/p{n}")), "offset": 1});
    call(&web, "web.fetch", again(super::KEEP_PAGES)).await;
    assert_eq!(seen.connections.load(Ordering::SeqCst), before);
    call(&web, "web.fetch", again(0)).await;
    assert_eq!(seen.connections.load(Ordering::SeqCst), before + 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_version_the_request_names_the_program_alone() {
    let (port, seen) = serve(Arc::new(|_, _| html("<p>x</p>"))).await;
    let web = Web::with_resolver(settings(true), " ", Arc::new(Arc::new(Table::default())));
    assert_eq!(format!("{web:?}"), "Web");
    call(
        &web,
        "web.fetch",
        fetch(&format!("http://127.0.0.1:{port}/")),
    )
    .await;
    let asked = seen.requests.lock().unwrap()[0].to_ascii_lowercase();
    assert!(asked.contains("user-agent: galamay\r\n"), "{asked}");
}

fn hop(status: u16, kind: Option<&str>, body: &str) -> super::Hop {
    let mut headers = hyper::HeaderMap::new();
    if let Some(k) = kind {
        headers.insert(hyper::header::CONTENT_TYPE, k.parse().unwrap());
    }
    super::Hop {
        status,
        headers,
        body: body.as_bytes().to_vec(),
        more: false,
    }
}

#[test]
fn a_search_service_that_fails_is_said_to_have_failed() {
    use galamay_node::web::{SearchSource, parse_search};
    let call = parse_search(&json!({"query": "x"})).unwrap();
    let url = url::Url::parse("https://search.example/search").unwrap();
    let ours = SearchSource::Searxng(url.clone());
    let present = |source: &SearchSource, hop: super::Hop| {
        let out = super::search::present(source, &url, &call, &hop);
        assert!(!out.ok, "{}", out.text);
        assert!(
            out.text.starts_with("The search was not done: "),
            "{}",
            out.text
        );
        out.text
    };
    let said = present(&ours, hop(500, None, ""));
    assert!(!said.contains("format=json"), "{said}");
    assert!(said.contains("No results were made up."), "{said}");
    let said = present(&ours, hop(403, None, ""));
    assert!(said.contains("format=json"), "{said}");
    let said = present(&ours, hop(304, None, ""));
    assert!(said.contains("HTTP 304 with no results"), "{said}");
    let said = present(
        &SearchSource::Duckduckgo,
        hop(200, Some("application/pdf"), "x"),
    );
    assert!(said.contains("a page of type application/pdf"), "{said}");
    // A page that names no type is read as a results page.
    let said = present(
        &SearchSource::Duckduckgo,
        hop(200, None, "Please prove you are a human"),
    );
    assert!(!said.contains("of type"), "{said}");
}

#[test]
fn result_pages_with_odd_markup_give_each_result_once() {
    use super::search::{Parsed, from_duckduckgo, from_searxng, unwrap_link};
    let page = url::Url::parse("https://stand-in.example/html/").unwrap();
    assert_eq!(unwrap_link("http://[", &page), None);
    assert_eq!(unwrap_link("https://duckduckgo.com/settings", &page), None);
    assert_eq!(
        unwrap_link("/about", &page).unwrap().as_str(),
        "https://stand-in.example/about"
    );
    let html = "<div class=result><a class=result__a href=https://one.example/>One</a>\
                <div class=result__snippet>first <div>inner</div> words</div>\
                <div class=result__snippet>second</div></div></a>\
                <div class=result><a class=result__a href=https://one.example/>Again</a></div>";
    let Parsed::Hits(hits) = from_duckduckgo(html, &page) else {
        panic!("no hits")
    };
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].title, "One");
    assert_eq!(hits[0].text, "first inner words");
    assert_eq!(
        from_duckduckgo("<p>No results found for that</p>", &page),
        Parsed::NoResults(0)
    );
    assert_eq!(
        from_duckduckgo("<p>complete the CAPTCHA</p>", &page),
        Parsed::BotCheck
    );
    let many: Vec<Value> = (0..205)
        .map(|n| json!({"url": format!("https://e.example/{n}"), "title": "t"}))
        .collect();
    let Ok(Parsed::Hits(hits)) = from_searxng(&json!({ "results": many }).to_string()) else {
        panic!("no hits")
    };
    assert_eq!(hits.len(), 200);
}

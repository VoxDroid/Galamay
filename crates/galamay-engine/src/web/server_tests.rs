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

//! The connection of a web call: the address is resolved here, every
//! address that comes back is checked, and the connection is made to one
//! of the addresses checked. Nothing resolves the name a second time, so a
//! name that answers differently the next time (DNS rebinding) gets no
//! second chance.
//!
//! One request, one connection: no pool, no cookies, no proxy, no
//! credentials from the system, and an answer that is compressed is
//! refused, so the size limit is a limit on the bytes that are read.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use galamay_node::web::{ip_allowed, same_site};
use http_body_util::{BodyExt as _, Full};
use hyper::body::Bytes;
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use url::Url;

/// Longest the lookup of a name may take.
pub(crate) const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest one connection attempt may take.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Most addresses tried for one name.
const MAX_ADDRESSES: usize = 4;

pub(crate) type Boxed<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Looks a name up. The engine uses the system's lookup; tests give names
/// the addresses they need.
pub(crate) trait Resolve: Send + Sync + 'static {
    /// The addresses of `host`.
    fn resolve(&self, host: &str) -> Boxed<io::Result<Vec<IpAddr>>>;
}

/// The system's lookup.
pub(crate) struct SystemResolver;

impl Resolve for SystemResolver {
    fn resolve(&self, host: &str) -> Boxed<io::Result<Vec<IpAddr>>> {
        let host = host.to_owned();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            Ok(found.map(|a| a.ip()).collect())
        })
    }
}

/// Why a connection was not made.
#[derive(Debug)]
pub(crate) struct ConnectError(pub String);

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConnectError {}

/// Waits for the connection to `addr`, at most `wait`.
async fn reach<T>(
    addr: SocketAddr,
    wait: Duration,
    connecting: impl Future<Output = io::Result<T>>,
) -> Result<T, String> {
    match tokio::time::timeout(wait, connecting).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(e)) => Err(format!("{addr}: {e}")),
        Err(_) => Err(format!("{addr}: no answer in time")),
    }
}

/// The connection must be to the address that was checked.
fn arrived(peer: io::Result<SocketAddr>, checked: IpAddr) -> Result<(), String> {
    let peer = peer.map_err(|e| e.to_string())?;
    if peer.ip() != checked {
        return Err("the connection went to another address".into());
    }
    Ok(())
}

/// Makes the connections of one hop. It resolves a name itself, checks every
/// address, and connects to the addresses it checked.
#[derive(Clone)]
pub(crate) struct Pinned {
    pub resolver: Arc<dyn Resolve>,
    /// Whether an address on this computer or network may be connected to.
    pub permit_local: bool,
    /// Where the connection went, for the caller and the tests.
    pub connected: Arc<Mutex<Vec<SocketAddr>>>,
}

impl tower_service::Service<hyper::Uri> for Pinned {
    type Response = TokioIo<TcpStream>;
    type Error = ConnectError;
    type Future = Boxed<Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: hyper::Uri) -> Self::Future {
        let me = self.clone();
        Box::pin(async move { me.connect(&uri).await })
    }
}

impl Pinned {
    async fn connect(&self, uri: &hyper::Uri) -> Result<TokioIo<TcpStream>, ConnectError> {
        let fail = |s: String| ConnectError(s);
        let host = uri
            .host()
            .ok_or_else(|| fail("the address has no host".into()))?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let port = uri.port_u16().unwrap_or(match uri.scheme_str() {
            Some("https") => 443,
            _ => 80,
        });
        let ips = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => {
                match tokio::time::timeout(RESOLVE_TIMEOUT, self.resolver.resolve(&host)).await {
                    Ok(Ok(v)) => v,
                    Ok(Err(e)) => return Err(fail(format!("the name {host} was not found ({e})"))),
                    Err(_) => return Err(fail(format!("looking up {host} took too long"))),
                }
            }
        };
        let ips = checked(&host, ips, self.permit_local).map_err(fail)?;
        let mut last = String::from("no address");
        for ip in ips.into_iter().take(MAX_ADDRESSES) {
            let addr = SocketAddr::new(ip, port);
            match reach(addr, CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
                Ok(stream) => {
                    let here = std::path::PathBuf::from(addr.to_string());
                    let peer = galamay_node::fault::at("web.peer", &here)
                        .and_then(|()| stream.peer_addr());
                    arrived(peer, ip).map_err(fail)?;
                    let _ = stream.set_nodelay(true);
                    self.connected
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(addr);
                    return Ok(TokioIo::new(stream));
                }
                Err(why) => last = why,
            }
        }
        Err(fail(format!("could not connect to {host} ({last})")))
    }
}

/// The addresses of `host` that may be used, or why none may. Every address
/// must pass: a name with one address that is not allowed among its answers
/// is refused whole, since that is how a name is made to lead inside.
pub(crate) fn checked(
    host: &str,
    ips: Vec<IpAddr>,
    permit_local: bool,
) -> Result<Vec<IpAddr>, String> {
    if ips.is_empty() {
        return Err(format!("the name {host} has no address"));
    }
    let mut out: Vec<IpAddr> = Vec::new();
    for ip in ips {
        ip_allowed(ip, permit_local)
            .map_err(|why| format!("the name {host} leads to {why}, so Galamay did not connect"))?;
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

/// What a redirect asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Redirect {
    /// Go to this address.
    Follow(Url),
    /// The page is somewhere else on another site; not followed.
    OtherSite(Url),
    /// Refused, and why.
    Refused(String),
}

/// Judges the `Location` of a redirect from `from`: an address on the same
/// site (the same name, with or without `www.`), only `http` or `https`, no
/// move from `https` to `http`, no user name or password in it.
pub(crate) fn redirect(from: &Url, location: &str) -> Redirect {
    let Ok(joined) = from.join(location.trim()) else {
        return Redirect::Refused("the page redirects to an address that is not valid".into());
    };
    let to = match galamay_node::web::parse_url(joined.as_str()) {
        Ok(u) => u,
        Err(e) => {
            return Redirect::Refused(format!(
                "the page redirects to an address that cannot be used ({e})"
            ));
        }
    };
    if from.scheme() == "https" && to.scheme() == "http" {
        return Redirect::Refused(
            "the page redirects from https to http, which Galamay does not follow".into(),
        );
    }
    let a = galamay_node::web::host_text(from);
    let b = galamay_node::web::host_text(&to);
    if same_site(&a, &b) {
        Redirect::Follow(to)
    } else {
        Redirect::OtherSite(to)
    }
}

/// Whether `to` is answered by the server that answered `from`: the same host
/// name and port. Another port may be another program. The step from `http` to
/// `https` at their usual ports counts as the same.
pub(crate) fn same_server(from: &Url, to: &Url) -> bool {
    let port = Url::port_or_known_default;
    let upgraded = (from.scheme(), port(from)) == ("http", Some(80))
        && (to.scheme(), port(to)) == ("https", Some(443));
    galamay_node::web::host_text(from) == galamay_node::web::host_text(to)
        && (port(from) == port(to) || upgraded)
}

/// What came back from one request.
pub(crate) struct Hop {
    pub status: u16,
    pub headers: HeaderMap,
    /// The body read, at most the limit.
    pub body: Vec<u8>,
    /// Whether the body is longer than what was read.
    pub more: bool,
}

/// The request of one hop.
pub(crate) struct HopRequest<'a> {
    pub method: &'a str,
    pub url: &'a Url,
    pub headers: &'a [(String, String)],
    pub body: Option<&'a str>,
    pub accept: &'a str,
    pub user_agent: &'a str,
    /// Most body bytes read.
    pub max_body: usize,
    /// Whether to read a body at all (not for HEAD, and not when the type
    /// is refused first: see `want_body`).
    pub want_body: &'a (dyn Fn(&HeaderMap, u16) -> bool + Send + Sync),
}

type HttpsClient =
    hyper_util::client::legacy::Client<hyper_rustls::HttpsConnector<Pinned>, Full<Bytes>>;

fn client(pinned: Pinned, provider: rustls::crypto::CryptoProvider) -> Result<HttpsClient, String> {
    let tls = hyper_rustls::HttpsConnectorBuilder::new()
        .with_provider_and_webpki_roots(provider)
        .map_err(|e| format!("secure connections could not be set up ({e})"))?
        .https_or_http()
        .enable_http1()
        .wrap_connector(pinned);
    Ok(
        hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .build(tls),
    )
}

/// Sends one request over a new connection and reads the answer, at most
/// `max_body` bytes of body. An answer with a content encoding is refused.
pub(crate) async fn send(pinned: Pinned, r: &HopRequest<'_>) -> Result<Hop, String> {
    send_over(pinned, r, rustls::crypto::ring::default_provider()).await
}

/// [`send`] with the given ciphers for a secure connection.
async fn send_over(
    pinned: Pinned,
    r: &HopRequest<'_>,
    provider: rustls::crypto::CryptoProvider,
) -> Result<Hop, String> {
    let uri: hyper::Uri = r
        .url
        .as_str()
        .parse()
        .map_err(|_| "the address could not be read".to_string())?;
    // The address the connection uses must be the one that was judged.
    let judged = galamay_node::web::host_text(r.url);
    let used = uri
        .host()
        .map(|h| {
            h.trim_start_matches('[')
                .trim_end_matches(']')
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if used.trim_end_matches('.') != judged {
        return Err("the address was read in two ways, so Galamay did not send it".into());
    }
    let method = hyper::Method::from_bytes(r.method.as_bytes())
        .map_err(|_| "the method is not valid".to_string())?;
    let mut b = hyper::Request::builder()
        .method(method)
        .uri(uri)
        .header(hyper::header::USER_AGENT, r.user_agent)
        .header(hyper::header::ACCEPT, r.accept)
        .header(hyper::header::ACCEPT_ENCODING, "identity");
    for (k, v) in r.headers {
        let name = HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| format!("the header name {k:?} is not valid"))?;
        let mut value = HeaderValue::from_str(v)
            .map_err(|_| format!("the value of header {k} is not valid"))?;
        value.set_sensitive(galamay_node::web::secret_name(k));
        b = b.header(name, value);
    }
    let body = Full::new(Bytes::from(r.body.unwrap_or("").to_owned()));
    let req = b
        .body(body)
        .map_err(|e| format!("the request could not be built ({e})"))?;
    let resp = client(pinned, provider)?
        .request(req)
        .await
        .map_err(|e| describe(&e))?;
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    if let Some(enc) = headers.get(hyper::header::CONTENT_ENCODING) {
        let enc = enc.to_str().unwrap_or("?").trim().to_ascii_lowercase();
        if !enc.is_empty() && enc != "identity" {
            return Err(format!(
                "the server answered with content encoded as {} even though Galamay asked for none, and does not read that",
                crate::mapping::clip(&enc, 40)
            ));
        }
    }
    let mut body = Vec::new();
    let mut more = false;
    if (r.want_body)(&headers, status) {
        let mut inc = resp.into_body();
        while let Some(frame) = inc.frame().await {
            let frame = frame.map_err(|e| format!("the answer was cut off ({e})"))?;
            if let Ok(data) = frame.into_data() {
                let room = r.max_body.saturating_sub(body.len());
                if data.len() > room {
                    body.extend_from_slice(&data[..room]);
                    more = true;
                    break;
                }
                body.extend_from_slice(&data);
            }
        }
    }
    Ok(Hop {
        status,
        headers,
        body,
        more,
    })
}

/// A client error in plain words, without internals.
fn describe(e: &hyper_util::client::legacy::Error) -> String {
    use std::error::Error as _;
    // The connector's own reason is the useful part.
    let mut src: Option<&(dyn std::error::Error + 'static)> = e.source();
    while let Some(s) = src {
        if let Some(c) = s.downcast_ref::<ConnectError>() {
            return c.0.clone();
        }
        src = s.source();
    }
    let text = e.to_string();
    if e.is_connect() {
        let deep = e.source().map_or(text.clone(), ToString::to_string);
        return format!("the connection failed ({deep})");
    }
    format!("the request failed ({text})")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_credential_stays_with_the_host_and_port_it_was_given_for() {
        let same = |a: &str, b: &str| same_server(&Url::parse(a).unwrap(), &Url::parse(b).unwrap());
        assert!(same("https://site.example/a", "https://site.example/b"));
        assert!(same("https://site.example/a", "https://site.example:443/b"));
        assert!(same("http://site.example/a", "https://site.example/a"));
        assert!(!same(
            "https://site.example/a",
            "https://site.example:8443/a"
        ));
        assert!(!same("http://127.0.0.1:3000/a", "http://127.0.0.1:4000/a"));
        assert!(!same(
            "http://site.example:8080/a",
            "https://site.example/a"
        ));
        assert!(!same(
            "http://site.example/a",
            "https://site.example:8443/a"
        ));
        assert!(!same(
            "https://site.example/a",
            "https://www.site.example/a"
        ));
    }

    #[test]
    fn every_address_of_a_name_must_pass() {
        let ok = |l: &[&str], local| {
            checked(
                "x.example",
                l.iter().map(|s| s.parse().unwrap()).collect(),
                local,
            )
        };
        assert!(ok(&["93.184.216.34", "2606:2800::1"], false).is_ok());
        assert!(ok(&["93.184.216.34", "127.0.0.1"], false).is_err());
        assert!(ok(&["127.0.0.1"], false).is_err());
        assert!(ok(&["127.0.0.1"], true).is_ok());
        assert!(ok(&["93.184.216.34", "169.254.169.254"], true).is_err());
        assert!(ok(&["::ffff:10.0.0.1"], false).is_err());
        assert!(ok(&[], true).is_err());
        let again = ok(&["8.8.8.8", "8.8.8.8"], false).unwrap();
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn a_redirect_stays_on_the_site_and_never_downgrades() {
        let from = u("https://example.com/a/b");
        assert_eq!(
            redirect(&from, "/c"),
            Redirect::Follow(u("https://example.com/c"))
        );
        assert_eq!(
            redirect(&from, "d?x=1"),
            Redirect::Follow(u("https://example.com/a/d?x=1"))
        );
        assert_eq!(
            redirect(&from, "https://www.example.com/"),
            Redirect::Follow(u("https://www.example.com/"))
        );
        assert!(matches!(
            redirect(&from, "https://other.example/"),
            Redirect::OtherSite(_)
        ));
        assert!(matches!(
            redirect(&from, "//other.example/"),
            Redirect::OtherSite(_)
        ));
        for bad in [
            "http://example.com/",
            "file:///etc/passwd",
            "ftp://example.com/",
            "javascript:alert(1)",
            "data:text/plain,x",
            "https://user:pw@example.com/",
            "http://",
            "https://exa mple.com/",
        ] {
            assert!(
                matches!(redirect(&from, bad), Redirect::Refused(_)),
                "{bad}"
            );
        }
        // From http, an upgrade to https is fine.
        let plain = u("http://example.com/");
        assert_eq!(
            redirect(&plain, "https://example.com/x"),
            Redirect::Follow(u("https://example.com/x"))
        );
        // A redirect into this computer is another site: it is judged on its own.
        assert!(matches!(
            redirect(&from, "https://127.0.0.1/"),
            Redirect::OtherSite(_)
        ));
    }

    /// Answers a name with what the test says, or never.
    struct Names(Option<Vec<IpAddr>>);

    impl Resolve for Names {
        fn resolve(&self, _: &str) -> Boxed<io::Result<Vec<IpAddr>>> {
            let answer = self.0.clone();
            Box::pin(async move {
                match answer {
                    Some(ips) if ips.is_empty() => Err(io::Error::other("no such name")),
                    Some(ips) => Ok(ips),
                    None => std::future::pending().await,
                }
            })
        }
    }

    fn pinned(names: Names) -> Pinned {
        Pinned {
            resolver: Arc::new(names),
            permit_local: true,
            connected: Arc::default(),
        }
    }

    fn here() -> Names {
        Names(Some(vec![IpAddr::from([127, 0, 0, 1])]))
    }

    /// A server on this computer that gives `answer` to one request and
    /// closes.
    async fn answering(answer: &'static [u8]) -> u16 {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut got = [0u8; 2048];
                let _ = s.read(&mut got).await;
                let _ = s.write_all(answer).await;
                let _ = s.shutdown().await;
            }
        });
        port
    }

    async fn ask(
        names: Names,
        url: &str,
        method: &str,
        headers: &[(&str, &str)],
    ) -> Result<Hop, String> {
        let url = u(url);
        let headers: Vec<(String, String)> = headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        send(
            pinned(names),
            &HopRequest {
                method,
                url: &url,
                headers: &headers,
                body: None,
                accept: "*/*",
                user_agent: "test",
                max_body: 8,
                want_body: &|_, _| true,
            },
        )
        .await
    }

    async fn why(names: Names, url: &str) -> String {
        ask(names, url, "GET", &[])
            .await
            .map(|h| h.status)
            .unwrap_err()
    }

    #[tokio::test]
    async fn a_connection_that_cannot_be_made_says_why_in_plain_words() {
        let none = why(Names(Some(Vec::new())), "http://gone.invalid/").await;
        assert!(none.contains("was not found"), "{none}");
        // Taken and not listened on, so that no other test can answer there.
        let taken = tokio::net::TcpSocket::new_v4().unwrap();
        taken.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = taken.local_addr().unwrap().port();
        let shut = why(here(), &format!("http://site.invalid:{port}/")).await;
        assert!(shut.contains("could not connect to site.invalid"), "{shut}");
        assert!(shut.contains(&format!("127.0.0.1:{port}")), "{shut}");
        let lost = tower_service::Service::call(
            &mut pinned(here()),
            hyper::Uri::from_static("/only/a/path"),
        )
        .await
        .map(|_| ())
        .unwrap_err();
        assert!(lost.to_string().contains("no host"), "{lost}");
    }

    #[tokio::test]
    async fn a_name_that_is_never_answered_is_given_up() {
        let why = why(Names(None), "http://slow.invalid/").await;
        assert!(why.contains("took too long"), "{why}");
    }

    #[tokio::test]
    async fn the_systems_lookup_gives_this_computer_for_its_own_name() {
        let ips = SystemResolver.resolve("localhost").await.unwrap();
        assert!(
            !ips.is_empty() && ips.iter().all(IpAddr::is_loopback),
            "{ips:?}"
        );
    }

    #[tokio::test]
    async fn a_request_that_cannot_be_written_is_not_sent() {
        let long = format!("http://site.invalid/{}", "a".repeat(70_000));
        assert!(why(here(), &long).await.contains("could not be read"));
        let at = "http://site.invalid:9/";
        for (method, headers, words) in [
            ("GE T", &[][..], "method is not valid"),
            ("GET", &[("bad name", "x")][..], "header name"),
            (
                "GET",
                &[("x-note", "two\nlines")][..],
                "value of header x-note",
            ),
        ] {
            let why = ask(here(), at, method, headers)
                .await
                .map(|h| h.status)
                .unwrap_err();
            assert!(why.contains(words), "{why}");
        }
    }

    #[tokio::test]
    async fn an_answer_galamay_cannot_take_is_refused_with_its_reason() {
        let at = |port: u16| format!("http://site.invalid:{port}/");
        let zipped =
            answering(b"HTTP/1.1 200 OK\r\nContent-Encoding: GZip\r\nContent-Length: 2\r\n\r\nxx")
                .await;
        let said = why(here(), &at(zipped)).await;
        assert!(said.contains("encoded as gzip"), "{said}");
        let cut = answering(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort").await;
        let said = why(here(), &at(cut)).await;
        assert!(said.contains("cut off"), "{said}");
        let other = answering(b"this is not HTTP\r\n\r\n").await;
        let said = why(here(), &at(other)).await;
        assert!(said.starts_with("the request failed"), "{said}");
        // A secure address answered by a server that speaks no TLS.
        let said = why(here(), &format!("https://127.0.0.1:{other}/")).await;
        assert!(said.starts_with("the connection failed"), "{said}");
    }

    #[tokio::test]
    async fn a_body_is_read_up_to_its_limit_without_what_trails_it() {
        let trailed = answering(
            b"HTTP/1.1 200 OK\r\nContent-Encoding: identity\r\nTransfer-Encoding: chunked\r\nTrailer: x-sum\r\n\r\n5\r\nhello\r\n0\r\nx-sum: 1\r\n\r\n",
        )
        .await;
        let hop = ask(
            here(),
            &format!("http://site.invalid:{trailed}/"),
            "GET",
            &[],
        )
        .await
        .unwrap();
        assert_eq!((hop.body.as_slice(), hop.more), (&b"hello"[..], false));
        let long = answering(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nabcdefghijkl").await;
        let hop = ask(here(), &format!("http://site.invalid:{long}/"), "GET", &[])
            .await
            .unwrap();
        assert_eq!((hop.body.as_slice(), hop.more), (&b"abcdefgh"[..], true));
    }

    #[tokio::test]
    async fn an_address_that_does_not_answer_is_given_up_on() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 9));
        let wait = Duration::from_millis(20);
        let never = std::future::pending::<io::Result<()>>();
        assert_eq!(
            reach(addr, wait, never).await,
            Err("127.0.0.1:9: no answer in time".into())
        );
        let refused = async { Err::<(), _>(io::Error::other("refused")) };
        assert_eq!(
            reach(addr, wait, refused).await,
            Err("127.0.0.1:9: refused".into())
        );
        assert_eq!(reach(addr, wait, async { Ok(7) }).await, Ok(7));
    }

    #[test]
    fn a_connection_that_is_not_to_the_address_that_was_checked_is_refused() {
        let checked = IpAddr::from([93, 184, 216, 34]);
        let to = |ip: [u8; 4]| Ok(SocketAddr::from((ip, 443)));
        assert_eq!(arrived(to([93, 184, 216, 34]), checked), Ok(()));
        assert_eq!(
            arrived(to([127, 0, 0, 1]), checked),
            Err("the connection went to another address".into())
        );
        // A connection that cannot say where it went is not used.
        assert_eq!(
            arrived(Err(io::Error::other("gone")), checked),
            Err("gone".into())
        );
    }

    #[tokio::test]
    async fn without_usable_ciphers_nothing_is_sent() {
        let url = Url::parse("https://example.test/").unwrap();
        let mut provider = rustls::crypto::ring::default_provider();
        provider.cipher_suites.clear();
        let names = here();
        let connections = Arc::<Mutex<Vec<SocketAddr>>>::default();
        let mut through = pinned(names);
        through.connected = connections.clone();
        let want_body = |_: &HeaderMap, _: u16| true;
        let request = HopRequest {
            method: "GET",
            url: &url,
            headers: &[],
            body: None,
            accept: "*/*",
            user_agent: "test",
            max_body: 100,
            want_body: &want_body,
        };
        let why = send_over(through, &request, provider)
            .await
            .map(|h| h.status)
            .unwrap_err();
        assert!(
            why.starts_with("secure connections could not be set up ("),
            "{why}"
        );
        assert!(connections.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_address_that_could_be_read_in_two_ways_is_not_sent_to() {
        // The address is written one way in the URL and another way when it
        // is judged.
        assert_eq!(
            why(here(), "http://[::ffff:93.184.216.34]/").await,
            "the address was read in two ways, so Galamay did not send it"
        );
    }

    #[tokio::test]
    async fn a_request_with_more_headers_than_can_be_held_is_not_sent() {
        let names: Vec<String> = (0..40_000).map(|i| format!("x-{i}")).collect();
        let headers: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "1")).collect();
        let why = ask(here(), "http://site.invalid:9/", "GET", &headers)
            .await
            .map(|h| h.status)
            .unwrap_err();
        assert!(why.starts_with("the request could not be built ("), "{why}");
    }

    #[tokio::test]
    async fn an_empty_content_encoding_is_taken_as_none() {
        let port =
            answering(b"HTTP/1.1 200 OK\r\nContent-Encoding: \r\nContent-Length: 2\r\n\r\nok")
                .await;
        let url = format!("http://site.invalid:{port}/");
        let hop = ask(here(), &url, "GET", &[]).await.unwrap();
        assert_eq!(hop.body, b"ok");
    }

    #[tokio::test]
    async fn a_connection_that_cannot_say_where_it_went_is_not_used() {
        let port = answering(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
        let at = std::path::PathBuf::from(format!("127.0.0.1:{port}"));
        let _armed = galamay_node::fault::arm("web.peer", &at, 0, io::ErrorKind::Other);
        let url = format!("http://site.invalid:{port}/");
        assert_eq!(why(here(), &url).await, "web.peer failed (test)");
    }
}

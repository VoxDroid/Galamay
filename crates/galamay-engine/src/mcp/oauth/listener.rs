//! Where the browser brings the answer of a sign-in: a listener on this
//! computer only, on a port the system picks, for one path. It takes one
//! answer that has the right `state`, shows a small fixed page and closes.
//! Nothing it receives is put into a page.

use std::net::Ipv4Addr;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;

/// Longest one connection may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest request head read.
const MAX_HEAD: usize = 16 * 1024;
/// Connections read at the same time.
const MAX_CONNECTIONS: usize = 16;

const DONE_PAGE: &str = "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Galamay</title></head>\n<body><p>Go back to Galamay. You can close this tab.</p></body></html>\n";
const NOTHING_PAGE: &str = "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Galamay</title></head>\n<body><p>There is nothing here.</p></body></html>\n";

/// What the browser brought. No `Debug`: it holds the code.
pub(crate) struct Answer {
    /// The code, or why there is none.
    pub code: Result<String, String>,
    /// The issuer the answer names, when it names one.
    pub iss: Option<String>,
}

/// The listener of one sign-in.
pub(crate) struct Listener {
    socket: TcpListener,
    path: String,
    port: u16,
}

impl Listener {
    /// Listens on `127.0.0.1` for `path`.
    pub(crate) async fn bind(path: String) -> Result<Listener, String> {
        let fail = |e: std::io::Error| format!("Galamay could not wait for the answer ({e})");
        let (socket, port) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .and_then(|socket| {
                galamay_node::fault::at("signin.listen", std::path::Path::new(&path))
                    .and_then(|()| socket.local_addr())
                    .map(|at| (socket, at.port()))
            })
            .map_err(fail)?;
        Ok(Listener { socket, path, port })
    }

    /// The address the authorization server is to send the browser to.
    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, self.path)
    }

    /// Waits for the answer whose `state` is `state`. Anything else is
    /// turned away and the wait goes on. Returns once; the listener closes.
    pub(crate) async fn answer(self, state: &str) -> Result<Answer, String> {
        let host = format!("127.0.0.1:{}", self.port);
        let mut reading = JoinSet::new();
        loop {
            tokio::select! {
                got = self.socket.accept(), if reading.len() < MAX_CONNECTIONS => {
                    let (socket, _) = got
                        .and_then(|got| {
                            let at = std::path::Path::new(&self.path);
                            galamay_node::fault::at("signin.accept", at).map(|()| got)
                        })
                        .map_err(|e| format!("Galamay could not take the answer ({e})"))?;
                    let (path, host, state) = (self.path.clone(), host.clone(), state.to_owned());
                    reading.spawn(async move {
                        tokio::time::timeout(READ_TIMEOUT, serve(socket, &path, &host, &state))
                            .await
                            .ok()
                            .flatten()
                    });
                }
                Some(done) = reading.join_next(), if !reading.is_empty() => {
                    if let Ok(Some(answer)) = done {
                        return Ok(answer);
                    }
                }
            }
        }
    }
}

/// Reads one request and answers it; the answer of the sign-in when it is
/// the one waited for.
async fn serve(mut socket: TcpStream, path: &str, host: &str, state: &str) -> Option<Answer> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = socket.read(&mut chunk).await.ok()?;
        if n == 0 || head.len() + n > MAX_HEAD {
            return None;
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let answer = read(&head, path, host, state);
    let (status, page) = match answer {
        Some(_) => ("200 OK", DONE_PAGE),
        None => ("404 Not Found", NOTHING_PAGE),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    // The answer counts even when the page cannot be sent.
    let _ = socket.write_all(response.as_bytes()).await;
    let _ = socket.shutdown().await;
    answer
}

/// The answer in a request head, when it is a `GET` of `path` on `host` with
/// the right `state`.
fn read(head: &[u8], path: &str, host: &str, state: &str) -> Option<Answer> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    request.parse(head).ok().filter(|s| s.is_complete())?;
    if request.method != Some("GET") {
        return None;
    }
    let named = request
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("host"))?;
    if named.value != host.as_bytes() {
        return None;
    }
    let (at, query) = request.path.and_then(|p| p.split_once('?'))?;
    if at != path {
        return None;
    }
    let (mut code, mut got_state, mut iss, mut error) = (None, None, None, None);
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        let slot = match k.as_ref() {
            "code" => &mut code,
            "state" => &mut got_state,
            "iss" => &mut iss,
            "error" => &mut error,
            _ => continue,
        };
        // A parameter given twice could be read two ways.
        if slot.replace(v.into_owned()).is_some() {
            return None;
        }
    }
    if !crate::secure::ct_eq(got_state?.as_bytes(), state.as_bytes()) {
        return None;
    }
    let code = match (code, error) {
        (_, Some(e)) => Err(match super::protocol::error_code(&e) {
            Some("access_denied") => "the sign-in was refused in the browser".to_string(),
            Some(c) => format!("the authorization server answered with an error ({c})"),
            None => "the authorization server answered with an error".to_string(),
        }),
        (Some(c), None) if super::protocol::plain_token(&c) => Ok(c),
        _ => return None,
    };
    Some(Answer { code, iss })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const HOST: &str = "127.0.0.1:5";

    fn head(target: &str, host: &str) -> Vec<u8> {
        format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").into_bytes()
    }

    #[test]
    fn only_the_right_path_host_and_state_are_an_answer() {
        let ok = read(&head("/c/x?code=ab&state=s1", HOST), "/c/x", HOST, "s1").unwrap();
        assert_eq!(ok.code, Ok("ab".to_string()));
        for (target, host) in [
            ("/c/y?code=ab&state=s1", HOST),
            ("/c/x?code=ab&state=s2", HOST),
            ("/c/x?code=ab&state=s1x", HOST),
            ("/c/x?code=ab", HOST),
            ("/c/x?state=s1", HOST),
            ("/c/x?code=ab&code=cd&state=s1", HOST),
            ("/c/x?code=ab&state=s1&state=s1", HOST),
            ("/c/x", HOST),
            ("/c/x?code=ab&state=s1", "evil.example:5"),
        ] {
            assert!(
                read(&head(target, host), "/c/x", HOST, "s1").is_none(),
                "{target} {host}"
            );
        }
        let post = b"POST /c/x?code=ab&state=s1 HTTP/1.1\r\nHost: 127.0.0.1:5\r\n\r\n";
        assert!(read(post, "/c/x", HOST, "s1").is_none());
        let denied = read(
            &head(
                "/c/x?error=access_denied&state=s1&error_description=<b>",
                HOST,
            ),
            "/c/x",
            HOST,
            "s1",
        )
        .unwrap();
        assert_eq!(
            denied.code,
            Err("the sign-in was refused in the browser".to_string())
        );
    }

    #[tokio::test]
    async fn an_answer_that_cannot_be_waited_for_is_said() {
        let arm = |point, path: &str| {
            galamay_node::fault::arm(
                point,
                std::path::Path::new(path),
                0,
                std::io::ErrorKind::PermissionDenied,
            )
        };
        let armed = arm("signin.listen", "/c/no-listen");
        let why = Listener::bind("/c/no-listen".into()).await.err().unwrap();
        assert!(
            why.starts_with("Galamay could not wait for the answer ("),
            "{why}"
        );
        drop(armed);

        let listener = Listener::bind("/c/no-accept".into()).await.unwrap();
        let _armed = arm("signin.accept", "/c/no-accept");
        let at = url::Url::parse(&listener.redirect_uri()).unwrap();
        let answer = tokio::spawn(listener.answer("s1"));
        let _browser = TcpStream::connect(("127.0.0.1", at.port().unwrap()))
            .await
            .unwrap();
        let why = answer.await.unwrap().err().unwrap();
        assert!(
            why.starts_with("Galamay could not take the answer ("),
            "{why}"
        );
    }
}

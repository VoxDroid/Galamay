//! The parts of OAuth that signing in to a tool server needs: protected
//! resource metadata (RFC 9728), authorization server metadata (RFC 8414,
//! or OpenID configuration), dynamic client registration (RFC 7591), and the
//! token and revocation requests.
//!
//! Every address here comes from a server and is not trusted. Each one is
//! judged before it is used and the connection is made with the web tools'
//! address guard ([`crate::web::net`]): `https` only, nothing on this
//! computer or network unless the tool server itself is there, no redirect
//! followed, a limit on time and size.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use galamay_node::web::{HostClass, check_target, classify_host, host_text, parse_url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::web::net::{self, HopRequest, Pinned, Resolve};

/// Longest one request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Largest answer read.
const MAX_BODY: usize = 256 * 1024;
/// Longest token, code or client secret taken.
const MAX_TOKEN: usize = 8 * 1024;
/// Longest address taken from a server.
const MAX_ADDRESS: usize = 2_000;
/// Longest list of scopes, as one text.
const MAX_SCOPE: usize = 2_000;

/// Whether the host of `url` is this computer.
fn loopback(url: &Url) -> bool {
    url.host().is_some_and(|host| match host {
        url::Host::Domain(d) => d.trim_end_matches('.').eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(a) => a.is_loopback(),
        url::Host::Ipv6(a) => a.is_loopback(),
    })
}

/// A tool server's address as a web address: `ws` as `http`, `wss` as
/// `https`.
fn as_web(address: &str) -> Result<Url, String> {
    let lower = address.to_ascii_lowercase();
    let swapped = if lower.starts_with("ws://") {
        format!("http://{}", &address[5..])
    } else if lower.starts_with("wss://") {
        format!("https://{}", &address[6..])
    } else {
        address.to_owned()
    };
    parse_url(&swapped).map_err(|_| "the server's address could not be read".to_string())
}

/// Whether two addresses are on the same host, or one host is below the
/// other. Ports do not count.
pub(crate) fn related(a: &Url, b: &Url) -> bool {
    match (a.host(), b.host()) {
        (Some(url::Host::Domain(a)), Some(url::Host::Domain(b))) => {
            let (a, b) = (a.trim_end_matches('.'), b.trim_end_matches('.'));
            let below = |x: &str, y: &str| x.strip_suffix(y).is_some_and(|r| r.ends_with('.'));
            a == b || below(a, b) || below(b, a)
        }
        (a, b) => a.is_some() && a == b,
    }
}

/// The host of `url`, with the port when it is not the usual one.
pub(crate) fn shown_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    match url.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_owned(),
    }
}

/// How sign-in requests for one tool server reach the network.
#[derive(Clone)]
pub(crate) struct Net {
    resolver: Arc<dyn Resolve>,
    /// The tool server's address, as a web address.
    server: Url,
    /// The same as the user wrote it.
    configured: String,
}

/// An address that may be used, and whether it may lead to this computer or
/// network.
#[derive(Debug)]
pub(crate) struct Address {
    pub url: Url,
    local: bool,
}

impl Net {
    pub(crate) fn new(server: &str, resolver: Arc<dyn Resolve>) -> Result<Net, String> {
        Ok(Net {
            resolver,
            server: as_web(server)?,
            configured: server.to_owned(),
        })
    }

    /// The host of the tool server, for the user.
    pub(crate) fn server_host(&self) -> String {
        shown_host(&self.server)
    }

    /// Whether `url` may lead to this computer or network: only when the
    /// tool server is there itself. A server on this computer may name this
    /// computer; a server with a local name or number may name only that
    /// same host.
    fn may_be_local(&self, url: &Url) -> bool {
        if loopback(&self.server) {
            loopback(url)
        } else {
            matches!(classify_host(&self.server), HostClass::Local(_))
                && host_text(url) == host_text(&self.server)
        }
    }

    /// Judges an address a server named.
    pub(crate) fn address(&self, raw: &str) -> Result<Address, String> {
        if raw.len() > MAX_ADDRESS {
            return Err("the server named an address that is too long".into());
        }
        let url = parse_url(raw)
            .map_err(|e| format!("the server named an address Galamay cannot use: {e}"))?;
        if url.fragment().is_some() {
            return Err("the server named an address with a # part".into());
        }
        let local = self.may_be_local(&url);
        if url.scheme() == "http" && !(loopback(&self.server) && loopback(&url)) {
            return Err(format!(
                "the server named an address at {} that is not https",
                shown_host(&url)
            ));
        }
        check_target(&url, local).map_err(|_| {
            format!(
                "the server named an address at {} that Galamay does not connect to: it is on this computer or your network, or is not a web server",
                shown_host(&url)
            )
        })?;
        Ok(Address { url, local })
    }

    /// The addresses of the name in `to`, checked, for the page the browser
    /// is about to open: the browser is not sent where Galamay would not go.
    pub(crate) async fn check_name(&self, to: &Address) -> Result<(), String> {
        let host = host_text(&to.url);
        let ips = match host.parse() {
            Ok(ip) => vec![ip],
            Err(_) => tokio::time::timeout(REQUEST_TIMEOUT, self.resolver.resolve(&host))
                .await
                .map_err(|_| format!("looking up {host} took too long"))?
                .map_err(|_| format!("the name {host} was not found"))?,
        };
        net::checked(&host, ips, to.local).map(|_| ())
    }

    /// One request. A redirect is an answer like any other: not followed.
    async fn send(
        &self,
        method: &str,
        to: &Address,
        headers: &[(String, String)],
        body: Option<&str>,
    ) -> Result<(u16, Vec<u8>), String> {
        let pinned = Pinned {
            resolver: self.resolver.clone(),
            permit_local: to.local,
            connected: Arc::default(),
        };
        let request = HopRequest {
            method,
            url: &to.url,
            headers,
            body,
            accept: "application/json",
            user_agent: "Galamay",
            max_body: MAX_BODY,
            want_body: &|_, _| true,
        };
        let hop = tokio::time::timeout(REQUEST_TIMEOUT, net::send(pinned, &request))
            .await
            .map_err(|_| {
                format!(
                    "{} did not answer within {} seconds",
                    shown_host(&to.url),
                    REQUEST_TIMEOUT.as_secs()
                )
            })??;
        if hop.more {
            return Err(format!(
                "the answer of {} is too large",
                shown_host(&to.url)
            ));
        }
        if (300..400).contains(&hop.status) {
            return Err(format!(
                "{} answered with a redirect, which Galamay does not follow here",
                shown_host(&to.url)
            ));
        }
        Ok((hop.status, hop.body))
    }

    /// The JSON object at `to`, or `None` when it answers something else
    /// than success.
    async fn get_json(&self, to: &Address) -> Result<Option<Value>, String> {
        let (status, body) = self.send("GET", to, &[], None).await?;
        if status != 200 {
            return Ok(None);
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("the answer of {} is not JSON", shown_host(&to.url)))?;
        if !v.is_object() {
            return Err(format!(
                "the answer of {} is not what was asked for",
                shown_host(&to.url)
            ));
        }
        Ok(Some(v))
    }
}

/// A parameter of the `Bearer` challenge in `WWW-Authenticate` headers.
pub(crate) fn challenge_param(headers: &[String], name: &str) -> Option<String> {
    for header in headers {
        let mut chars = header.chars().peekable();
        let mut bearer = false;
        let token = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
            let mut out = String::new();
            while let Some(c) = chars.peek() {
                if c.is_whitespace() || matches!(c, ',' | '=' | '"') {
                    break;
                }
                out.push(*c);
                chars.next();
            }
            out
        };
        while chars.peek().is_some() {
            while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
                chars.next();
            }
            let word = token(&mut chars);
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            if chars.peek() != Some(&'=') {
                if word.is_empty() {
                    // Something that fits nowhere: step over it.
                    chars.next();
                } else {
                    bearer = word.eq_ignore_ascii_case("bearer");
                }
                continue;
            }
            chars.next();
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            let value = if chars.peek() == Some(&'"') {
                chars.next();
                let mut out = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => out.extend(chars.next()),
                        other => out.push(other),
                    }
                }
                out
            } else {
                token(&mut chars)
            };
            if bearer && word.eq_ignore_ascii_case(name) {
                return Some(value);
            }
        }
    }
    None
}

/// The scopes in a text or a list, those that are valid, within the limit.
fn scopes_of<'a>(list: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut size = 0;
    for s in list {
        let ok = !s.is_empty()
            && s.bytes()
                .all(|b| b == 0x21 || (0x23..=0x7e).contains(&b) && b != 0x5c);
        if ok && size + s.len() < MAX_SCOPE && !out.iter().any(|o| o == s) {
            size += s.len() + 1;
            out.push(s.to_owned());
        }
    }
    out
}

/// What is known about where to sign in.
#[derive(Debug)]
pub(crate) struct Found {
    /// The authorization server, exactly as the tool server named it.
    pub issuer: String,
    /// What the token is for (RFC 8707).
    pub resource: String,
    /// Whether that takes in more than the tool server's own address.
    pub wider: bool,
    pub scopes: Vec<String>,
    pub authorization: Address,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    pub revocation_endpoint: Option<String>,
    /// Whether a client with a secret sends it in the form, not in a header.
    pub secret_in_form: bool,
    /// Whether the answer in the browser must name the issuer (RFC 9207).
    pub iss_required: bool,
}

/// How `resource` stands to the tool server's address: `None` when it names
/// something else; else whether it takes in more than that address, as a
/// folder above it or the bare host does. One `/` at the end does not count.
pub(crate) fn covers(resource: &str, server: &Url) -> Option<bool> {
    let r = as_web(resource).ok()?;
    if r.fragment().is_some() || r.origin() != server.origin() {
        return None;
    }
    if r.query().is_some() && r.query() != server.query() {
        return None;
    }
    let base = r.path().trim_end_matches('/');
    let rest = server.path().strip_prefix(base)?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let bare = |p: &str| p.strip_suffix('/').unwrap_or(p).to_owned();
    Some(bare(r.path()) != bare(server.path()) || r.query() != server.query())
}

/// The protected resource metadata of the tool server.
async fn resource_metadata(net: &Net, challenge: &[String]) -> Result<Value, String> {
    let places = match challenge_param(challenge, "resource_metadata") {
        Some(named) => vec![named],
        None => {
            let origin = net.server.origin().ascii_serialization();
            let path = net.server.path().trim_end_matches('/');
            let mut at = Vec::new();
            if !path.is_empty() {
                at.push(format!(
                    "{origin}/.well-known/oauth-protected-resource{path}"
                ));
            }
            at.push(format!("{origin}/.well-known/oauth-protected-resource"));
            at
        }
    };
    for place in places {
        let to = net.address(&place)?;
        if let Some(found) = net.get_json(&to).await? {
            return Ok(found);
        }
    }
    Err("the server does not say where to sign in (no protected resource metadata)".into())
}

/// Where the metadata of `issuer` may be, in the order to try.
fn metadata_places(issuer: &Url) -> Vec<String> {
    let origin = issuer.origin().ascii_serialization();
    let path = issuer.path().trim_end_matches('/');
    if path.is_empty() {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server"),
            format!("{origin}/.well-known/openid-configuration"),
        ]
    } else {
        vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
            format!("{origin}{path}/.well-known/openid-configuration"),
        ]
    }
}

/// Finds out where to sign in to the tool server, from what it answered with
/// its 401 (or nothing).
pub(crate) async fn discover(net: &Net, challenge: &[String]) -> Result<Found, String> {
    let resource = resource_metadata(net, challenge).await?;
    let named = resource
        .get("resource")
        .and_then(Value::as_str)
        .filter(|r| r.len() <= MAX_ADDRESS)
        .ok_or("the server's metadata does not name the resource")?;
    let Some(wider) = covers(named, &net.server) else {
        // Long enough to keep the whole host.
        return Err(format!(
            "the server's metadata is for another address than {}",
            crate::mcp::client::cut(&net.configured, 600)
        ));
    };
    let issuer = resource
        .get("authorization_servers")
        .and_then(Value::as_array)
        .and_then(|l| l.first())
        .and_then(Value::as_str)
        .ok_or("the server's metadata names no authorization server")?;
    let issuer_url = net.address(issuer)?.url;
    if issuer_url.query().is_some() {
        return Err("the authorization server's address has a query part".into());
    }
    let mut meta = None;
    for place in metadata_places(&issuer_url) {
        let to = net.address(&place)?;
        if let Some(found) = net.get_json(&to).await? {
            meta = Some(found);
            break;
        }
    }
    let meta = meta.ok_or_else(|| {
        format!(
            "the authorization server {} has no metadata to read",
            shown_host(&issuer_url)
        )
    })?;
    let text = |k: &str| meta.get(k).and_then(Value::as_str);
    let list = |k: &str| {
        meta.get(k)
            .and_then(Value::as_array)
            .map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>())
    };
    if text("issuer") != Some(issuer) {
        return Err(
            "the authorization server's metadata names another issuer than the one asked for"
                .into(),
        );
    }
    if !list("code_challenge_methods_supported").is_some_and(|l| l.contains(&"S256")) {
        return Err(
            "the authorization server does not say it supports PKCE with S256, so Galamay does not sign in there"
                .into(),
        );
    }
    if list("response_types_supported").is_some_and(|l| !l.contains(&"code")) {
        return Err("the authorization server does not offer the code flow".into());
    }
    // The address as it was judged, and as it was written.
    let endpoint = |k: &str| {
        let raw = text(k).ok_or_else(|| format!("the authorization server names no {k}"))?;
        net.address(raw).map(|judged| (judged, raw.to_owned()))
    };
    let (authorization, _) = endpoint("authorization_endpoint")?;
    net.check_name(&authorization).await?;
    let methods = list("token_endpoint_auth_methods_supported").unwrap_or_default();
    let challenged = challenge_param(challenge, "scope");
    let scopes = match &challenged {
        Some(s) => scopes_of(s.split(' ')),
        None => scopes_of(
            resource
                .get("scopes_supported")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        ),
    };
    Ok(Found {
        issuer: issuer.to_owned(),
        resource: named.to_owned(),
        wider,
        scopes,
        authorization,
        token_endpoint: endpoint("token_endpoint")?.1,
        registration_endpoint: match text("registration_endpoint") {
            Some(_) => Some(endpoint("registration_endpoint")?.1),
            None => None,
        },
        // A revocation address that cannot be used is left out.
        revocation_endpoint: endpoint("revocation_endpoint").ok().map(|(_, raw)| raw),
        secret_in_form: methods.contains(&"client_secret_post"),
        iss_required: meta
            .get("authorization_response_iss_parameter_supported")
            .and_then(Value::as_bool)
            == Some(true),
    })
}

/// How Galamay is known to an authorization server. No `Debug`: it may hold
/// a secret.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ClientCreds {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    #[serde(default)]
    pub secret_in_form: bool,
}

/// Whether `s` is visible ASCII of a sensible length, as a token or a client
/// id is.
pub(crate) fn plain_token(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_TOKEN && s.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// The `error` code of an OAuth answer, when it is one; its description is
/// never repeated, since it may quote what was sent.
pub(crate) fn error_code(code: &str) -> Option<&str> {
    (!code.is_empty()
        && code.len() <= 40
        && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
    .then_some(code)
}

fn error_of(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned))
        .and_then(|e| error_code(&e).map(|c| format!(" ({c})")))
        .unwrap_or_default()
}

/// Registers Galamay as a public client (RFC 7591).
pub(crate) async fn register(
    net: &Net,
    endpoint: &str,
    redirect_uri: &str,
    scopes: &[String],
) -> Result<ClientCreds, String> {
    let to = net.address(endpoint)?;
    let mut body = json!({
        "client_name": "Galamay",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native",
    });
    if !scopes.is_empty() {
        body["scope"] = Value::String(scopes.join(" "));
    }
    let headers = [("Content-Type".to_owned(), "application/json".to_owned())];
    let (status, answer) = net
        .send("POST", &to, &headers, Some(&body.to_string()))
        .await?;
    if !matches!(status, 200 | 201) {
        return Err(format!(
            "the authorization server did not register Galamay: HTTP {status}{}. A client ID from the service can be typed in instead",
            error_of(&answer)
        ));
    }
    let answer: Value = serde_json::from_slice(&answer)
        .map_err(|_| "the answer to the registration is not JSON".to_string())?;
    let text = |k: &str| answer.get(k).and_then(Value::as_str);
    let id = text("client_id")
        .filter(|s| plain_token(s))
        .ok_or("the authorization server registered no client ID")?;
    let secret = match text("client_secret") {
        Some(s) if plain_token(s) => Some(s.to_owned()),
        _ => None,
    };
    Ok(ClientCreds {
        id: id.to_owned(),
        secret,
        secret_in_form: text("token_endpoint_auth_method") == Some("client_secret_post"),
    })
}

/// The headers and body of a form request, with how the client proves who it
/// is.
fn form(creds: &ClientCreds, pairs: &[(&str, &str)]) -> (Vec<(String, String)>, String) {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        form.append_pair(k, v);
    }
    let mut headers = vec![(
        "Content-Type".to_owned(),
        "application/x-www-form-urlencoded".to_owned(),
    )];
    match &creds.secret {
        None => {
            form.append_pair("client_id", &creds.id);
        }
        Some(secret) if creds.secret_in_form => {
            form.append_pair("client_id", &creds.id);
            form.append_pair("client_secret", secret);
        }
        Some(secret) => {
            let part =
                |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
            let pair = format!("{}:{}", part(&creds.id), part(secret));
            headers.push((
                "Authorization".to_owned(),
                format!(
                    "Basic {}",
                    base64::engine::general_purpose::STANDARD.encode(pair)
                ),
            ));
        }
    }
    (headers, form.finish())
}

/// What the token address gave. No `Debug`.
pub(crate) struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_in: Option<u64>,
    pub scopes: Option<Vec<String>>,
}

/// Why no token came.
#[derive(Debug)]
pub(crate) enum TokenFailure {
    /// The authorization server said no: what was sent is of no more use.
    Refused(String),
    /// Something else went wrong; it may work later.
    Other(String),
}

impl TokenFailure {
    pub(crate) fn words(self) -> String {
        match self {
            Self::Refused(w) | Self::Other(w) => w,
        }
    }
}

/// One request to the token address: `grant` holds the grant type and what
/// goes with it.
pub(crate) async fn token(
    net: &Net,
    endpoint: &str,
    creds: &ClientCreds,
    resource: &str,
    grant: &[(&str, &str)],
) -> Result<Tokens, TokenFailure> {
    use TokenFailure::{Other, Refused};
    let to = net.address(endpoint).map_err(Other)?;
    let mut pairs = grant.to_vec();
    pairs.push(("resource", resource));
    let (headers, body) = form(creds, &pairs);
    let (status, answer) = net
        .send("POST", &to, &headers, Some(&body))
        .await
        .map_err(Other)?;
    if status != 200 {
        let why = format!(
            "the token address answered HTTP {status}{}",
            error_of(&answer)
        );
        return Err(if matches!(status, 400 | 401 | 403) {
            Refused(why)
        } else {
            Other(why)
        });
    }
    let answer: Value = serde_json::from_slice(&answer)
        .map_err(|_| Other("the answer of the token address is not JSON".into()))?;
    let text = |k: &str| answer.get(k).and_then(Value::as_str);
    let access = text("access_token")
        .filter(|s| plain_token(s))
        .ok_or_else(|| Other("the token address gave no token".into()))?;
    if !text("token_type").is_some_and(|t| t.eq_ignore_ascii_case("bearer")) {
        return Err(Other(
            "the token address gave a token of a kind Galamay does not know".into(),
        ));
    }
    let expires_in = answer
        .get("expires_in")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
    Ok(Tokens {
        access: access.to_owned(),
        refresh: text("refresh_token")
            .filter(|s| plain_token(s))
            .map(str::to_owned),
        expires_in,
        scopes: text("scope").map(|s| scopes_of(s.split(' '))),
    })
}

/// Asks the authorization server to end a token (RFC 7009). Whether it said
/// it did.
pub(crate) async fn revoke(
    net: &Net,
    endpoint: &str,
    creds: &ClientCreds,
    token: &str,
    kind: &str,
) -> bool {
    let Ok(to) = net.address(endpoint) else {
        return false;
    };
    let (headers, body) = form(creds, &[("token", token), ("token_type_hint", kind)]);
    matches!(
        net.send("POST", &to, &headers, Some(&body)).await,
        Ok((200, _))
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;
    use crate::web::net::SystemResolver;

    /// What the stand-in answers on each path, and what it was sent.
    #[derive(Default)]
    struct Stand {
        answers: Mutex<HashMap<String, (u16, String)>>,
        seen: Mutex<Vec<(String, String)>>,
    }

    impl Stand {
        fn say(&self, path: &str, status: u16, body: impl ToString) {
            self.answers
                .lock()
                .unwrap()
                .insert(path.to_owned(), (status, body.to_string()));
        }
    }

    async fn stand() -> (Arc<Stand>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let stand = Arc::new(Stand::default());
        let kept = stand.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let stand = kept.clone();
                tokio::spawn(async move {
                    let mut read = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let Ok(n) = socket.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        read.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&read).to_string();
                        let Some((head, body)) = text.split_once("\r\n\r\n") else {
                            continue;
                        };
                        let length = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if body.len() < length {
                            continue;
                        }
                        let path = head.split(' ').nth(1).unwrap_or("").to_owned();
                        stand
                            .seen
                            .lock()
                            .unwrap()
                            .push((head.to_owned(), body.to_owned()));
                        let (status, answer) = stand
                            .answers
                            .lock()
                            .unwrap()
                            .get(&path)
                            .cloned()
                            .unwrap_or((404, String::new()));
                        let reply = format!(
                            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nLocation: /elsewhere\r\nConnection: close\r\n\r\n{answer}",
                            answer.len()
                        );
                        let _ = socket.write_all(reply.as_bytes()).await;
                        return;
                    }
                });
            }
        });
        (stand, base)
    }

    const RESOURCE: &str = "/.well-known/oauth-protected-resource/mcp";
    const METADATA: &str = "/.well-known/oauth-authorization-server";

    fn resource(base: &str) -> Value {
        json!({"resource": format!("{base}/mcp"), "authorization_servers": [base],
               "scopes_supported": ["read", "read", "bad scope", "write"]})
    }

    fn metadata(base: &str) -> Value {
        json!({
            "issuer": base,
            "code_challenge_methods_supported": ["S256"],
            "response_types_supported": ["code"],
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "revocation_endpoint": "ftp://example.com/revoke",
        })
    }

    fn net(base: &str) -> Net {
        Net::new(&format!("{base}/mcp"), Arc::new(SystemResolver)).unwrap()
    }

    #[tokio::test]
    async fn a_service_that_says_too_little_or_something_else_is_not_signed_in_to() {
        let (stand, base) = stand().await;
        let net = net(&base);
        let why = || async { discover(&net, &[]).await.map(|_| ()).unwrap_err() };
        assert!(why().await.contains("no protected resource metadata"));

        for (body, said) in [
            ("<html>".to_owned(), "is not JSON"),
            ("[1]".to_owned(), "is not what was asked for"),
            (json!({}).to_string(), "does not name the resource"),
            (
                json!({"resource": "http://127.0.0.1:1/other"}).to_string(),
                "for another address",
            ),
            (
                json!({"resource": format!("{base}/mcp")}).to_string(),
                "names no authorization server",
            ),
            (
                json!({"resource": format!("{base}/mcp"),
                       "authorization_servers": [format!("{base}/?tenant=1")]})
                .to_string(),
                "has a query part",
            ),
            (
                json!({"resource": format!("{base}/mcp"),
                       "authorization_servers": ["http://192.168.1.1/"]})
                .to_string(),
                "that is not https",
            ),
        ] {
            stand.say(RESOURCE, 200, &body);
            let e = why().await;
            assert!(e.contains(said), "{body}: {e}");
        }
        stand.say(RESOURCE, 302, "");
        assert!(why().await.contains("does not follow"));
        stand.say(RESOURCE, 200, "x".repeat(MAX_BODY + 1));
        assert!(why().await.contains("too large"));

        stand.say(RESOURCE, 200, resource(&base));
        assert!(why().await.contains("has no metadata to read"));
        let without = |key: &str| {
            let mut m = metadata(&base);
            m.as_object_mut().unwrap().remove(key);
            m
        };
        let with = |key: &str, value: Value| {
            let mut m = metadata(&base);
            m[key] = value;
            m
        };
        for (body, said) in [
            (without("issuer"), "another issuer"),
            (without("code_challenge_methods_supported"), "PKCE"),
            (
                with("code_challenge_methods_supported", json!(["plain"])),
                "PKCE",
            ),
            (
                with("response_types_supported", json!(["token"])),
                "does not offer the code flow",
            ),
            (
                without("authorization_endpoint"),
                "names no authorization_endpoint",
            ),
            (without("token_endpoint"), "names no token_endpoint"),
            (
                with("token_endpoint", json!("https://10.0.0.1/token")),
                "does not connect to",
            ),
            (
                with("registration_endpoint", json!("https://example.com/#x")),
                "with a # part",
            ),
            (
                with("authorization_endpoint", json!("file:///authorize")),
                "cannot use",
            ),
        ] {
            stand.say(METADATA, 200, &body);
            let e = why().await;
            assert!(e.contains(said), "{body}: {e}");
        }

        stand.say(METADATA, 200, metadata(&base));
        let found = discover(&net, &[]).await.unwrap();
        assert_eq!(found.scopes, ["read", "write"]);
        // A revocation address that cannot be used is left out.
        assert!(found.revocation_endpoint.is_none() && found.registration_endpoint.is_none());
        assert!(!found.wider && !found.secret_in_form && !found.iss_required);
        // What the challenge names comes first.
        let challenge = [format!(
            "Bearer resource_metadata=\"{base}{RESOURCE}\", scope=\"admin\""
        )];
        assert_eq!(discover(&net, &challenge).await.unwrap().scopes, ["admin"]);
    }

    #[tokio::test]
    async fn registration_and_tokens_are_taken_only_when_they_are_whole_and_no_secret_is_repeated()
    {
        let (stand, base) = stand().await;
        let net = net(&base);
        let register_at = format!("{base}/register");
        let token_at = format!("{base}/token");
        let register = || register(&net, &register_at, "http://127.0.0.1:1/cb", &[]);
        for (status, body, said) in [
            (
                400,
                json!({"error": "invalid_client_metadata", "error_description": "s3cret"}),
                "HTTP 400 (invalid_client_metadata)",
            ),
            (
                500,
                json!({"error": "Bad Code s3cret"}),
                "HTTP 500. A client ID",
            ),
            (
                201,
                json!({"client_id": "two words"}),
                "registered no client ID",
            ),
        ] {
            stand.say("/register", status, body);
            let e = register().await.map(|_| ()).unwrap_err();
            assert!(e.contains(said) && !e.contains("s3cret"), "{e}");
        }
        stand.say("/register", 200, "no");
        assert!(
            register()
                .await
                .map(|_| ())
                .unwrap_err()
                .contains("not JSON")
        );
        stand.say(
            "/register",
            201,
            json!({"client_id": "abc", "client_secret": "has space"}),
        );
        let creds = register().await.unwrap();
        assert_eq!(
            (creds.id.as_str(), creds.secret, creds.secret_in_form),
            ("abc", None, false)
        );
        stand.say(
            "/register",
            201,
            json!({"client_id": "abc", "client_secret": "shh",
                   "token_endpoint_auth_method": "client_secret_post"}),
        );
        let in_form = register().await.unwrap();
        assert!(in_form.secret_in_form && in_form.secret.as_deref() == Some("shh"));

        let creds = ClientCreds {
            id: "abc".into(),
            secret: None,
            secret_in_form: false,
        };
        let token = |creds: &ClientCreds| {
            let creds = creds.clone();
            let (net, token_at) = (net.clone(), token_at.clone());
            async move { token(&net, &token_at, &creds, "res", &[("grant_type", "x")]).await }
        };
        for (status, body, refused, said) in [
            (
                400,
                json!({"error": "invalid_grant"}),
                true,
                "(invalid_grant)",
            ),
            (401, json!({}), true, "HTTP 401"),
            (503, json!({}), false, "HTTP 503"),
            (200, json!([]), false, "gave no token"),
            (200, json!({"access_token": "a b"}), false, "gave no token"),
            (
                200,
                json!({"access_token": "a", "token_type": "mac"}),
                false,
                "does not know",
            ),
            (200, json!({"access_token": "a"}), false, "does not know"),
        ] {
            stand.say("/token", status, body);
            let (is_refused, words) = match token(&creds).await.map(|_| ()).unwrap_err() {
                TokenFailure::Refused(w) => (true, w),
                TokenFailure::Other(w) => (false, w),
            };
            assert!(
                is_refused == refused && words.contains(said),
                "{status} {words}"
            );
        }
        stand.say("/token", 200, "no");
        let e = token(&creds).await.map(|_| ()).unwrap_err().words();
        assert!(e.contains("not JSON"), "{e}");
        stand.say(
            "/token",
            200,
            json!({"access_token": "a", "token_type": "BEARER", "expires_in": "60",
                   "refresh_token": "bad one", "scope": "x y"}),
        );
        let got = token(&creds).await.unwrap();
        assert_eq!(got.expires_in, Some(60));
        assert!(got.refresh.is_none());
        assert_eq!(got.scopes.unwrap(), ["x", "y"]);

        // How the client proves who it is.
        let last = || stand.seen.lock().unwrap().last().cloned().unwrap();
        assert!(last().1.contains("client_id=abc") && !last().0.contains("uthorization"));
        token(&in_form).await.unwrap();
        assert!(last().1.contains("client_secret=shh"));
        let in_header = ClientCreds {
            id: "a b".into(),
            secret: Some("p:q".into()),
            secret_in_form: false,
        };
        token(&in_header).await.unwrap();
        let basic = base64::engine::general_purpose::STANDARD.encode("a+b:p%3Aq");
        assert!(last().0.contains(&format!("Basic {basic}")), "{}", last().0);
        assert!(!last().1.contains("client_secret"));

        // Revoking: only a plain yes counts.
        let revoke_at = format!("{base}/revoke");
        stand.say("/revoke", 200, "");
        assert!(revoke(&net, &revoke_at, &creds, "t", "access_token").await);
        stand.say("/revoke", 503, "");
        assert!(!revoke(&net, &revoke_at, &creds, "t", "access_token").await);
        assert!(!revoke(&net, "https://10.0.0.1/revoke", &creds, "t", "access_token").await);
    }

    #[tokio::test]
    async fn an_address_a_server_names_is_judged_before_it_is_used() {
        let net = Net::new("wss://tools.example.com/mcp", Arc::new(SystemResolver)).unwrap();
        for (raw, said) in [
            (
                format!("https://example.com/{}", "a".repeat(MAX_ADDRESS)),
                "too long",
            ),
            ("https://example.com/#t".to_owned(), "# part"),
            ("http://tools.example.com/x".to_owned(), "not https"),
            ("http://127.0.0.1/x".to_owned(), "not https"),
            ("https://localhost/x".to_owned(), "does not connect"),
            ("https://[::1]/x".to_owned(), "does not connect"),
            ("https://0x7f.1/x".to_owned(), "does not connect"),
            ("https://169.254.169.254/x".to_owned(), "does not connect"),
        ] {
            let e = net.address(&raw).unwrap_err();
            assert!(e.contains(said), "{raw}: {e}");
        }
        let ok = net.address("https://login.example.com:8443/x").unwrap();
        assert_eq!(shown_host(&ok.url), "login.example.com:8443");
        let server = as_web("https://example.com/a/b?k=1").unwrap();
        for (resource, stands) in [
            ("https://example.com/a/b?k=1", Some(false)),
            ("https://example.com/a", Some(true)),
            ("https://example.com/a/b?k=2", None),
            ("https://example.com/a/bc", None),
            ("https://example.com/a/b/c", None),
            ("https://example.com/a/b#x", None),
            ("https://example.com:444/a/b", None),
            ("not an address", None),
        ] {
            assert_eq!(covers(resource, &server), stands, "{resource}");
        }
        assert_eq!(
            challenge_param(&["Basic x=1, Bearer a=\"q\\\"uote\" ,= b=2".into()], "a").as_deref(),
            Some("q\"uote")
        );
        assert_eq!(challenge_param(&["Basic a=1".into()], "a"), None);
        // Something that fits nowhere is stepped over.
        assert_eq!(
            challenge_param(&["Bearer \" scope=s".into()], "scope").as_deref(),
            Some("s")
        );
    }
}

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
    match url.host() {
        Some(url::Host::Domain(d)) => d.trim_end_matches('.').eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(a)) => a.is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        None => false,
    }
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
    let endpoint = |k: &str| -> Result<String, String> {
        let raw = text(k).ok_or_else(|| format!("the authorization server names no {k}"))?;
        net.address(raw)?;
        Ok(raw.to_owned())
    };
    let authorization = net.address(&endpoint("authorization_endpoint")?)?;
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
        token_endpoint: endpoint("token_endpoint")?,
        registration_endpoint: match text("registration_endpoint") {
            Some(_) => Some(endpoint("registration_endpoint")?),
            None => None,
        },
        // A revocation address that cannot be used is left out.
        revocation_endpoint: endpoint("revocation_endpoint").ok(),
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

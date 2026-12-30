//! The web tools `web.fetch`, `web.search` and `http.request` (section 6,
//! "Web tools"): reading their arguments, judging the address, and planning
//! the call.
//!
//! The node makes no network connection; it only decides. The engine makes
//! the request, after asking the node to journal it, and applies the same
//! address rules again to the address it connects to (the functions here are
//! shared, so both sides judge alike).
//!
//! Nothing here trusts a spelling of an address. The address is parsed once
//! by the URL parser the web uses (so `0x7f.1`, `2130706433` and
//! `[::ffff:127.0.0.1]` all arrive as the numbers they mean), and then only
//! the parsed host is judged.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde_json::{Map, Value, json};
use url::{Host, Url};

use crate::node::Inner;
use crate::policy::{Action, PlanResult};
use crate::seen::MASK_TEXT;
use crate::types::{Effect, Kind, Planned, Request, Verdict};

/// The name the journal and the approval give the built-in web tools, where
/// a connected server's name would stand. A dot cannot be part of a
/// server's name, so no server can have it.
pub const WEB_SERVER: &str = "galamay.web";
/// `web.fetch`.
pub const FETCH_TOOL: &str = "web.fetch";
/// `http.request`.
pub const REQUEST_TOOL: &str = "http.request";
/// `web.search`.
pub const SEARCH_TOOL: &str = "web.search";
/// Longest search words, in characters.
pub const QUERY_MAX: usize = 400;
/// How many results `web.search` gives when `count` is left out.
pub const SEARCH_COUNT_DEFAULT: usize = 8;
/// Most results `web.search` gives.
pub const SEARCH_COUNT_MAX: usize = 20;
/// The results page of the default search source (DuckDuckGo's page that
/// works without scripts).
pub const DUCKDUCKGO_ENDPOINT: &str = "https://html.duckduckgo.com/html/";
/// Longest address, in characters.
pub const URL_MAX: usize = 2_048;
/// Most headers of one request.
pub const HEADERS_MAX: usize = 20;
/// Longest request body, in bytes.
pub const BODY_MAX: usize = 256_000;
/// Most redirects followed for one call.
pub const REDIRECTS_MAX: usize = 5;
/// Most hosts in one allow-list.
pub const HOSTS_MAX: usize = 100;
/// The User-Agent every request carries is `Galamay/<version>`; this is the
/// part before the version.
pub const USER_AGENT_NAME: &str = "Galamay";

/// Whether `tool` is one of the web tools.
pub fn is_web_tool(tool: &str) -> bool {
    tool == FETCH_TOOL || tool == REQUEST_TOOL || tool == SEARCH_TOOL
}

/// Where `web.search` looks. Only the user sets it, in the desktop app.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchSource {
    /// DuckDuckGo's results page that needs no script (no key, no account).
    #[default]
    Duckduckgo,
    /// The user's own SearXNG instance, asked for its JSON output.
    Searxng(Url),
    /// SearXNG is chosen but no usable address is set.
    SearxngMissing,
}

impl SearchSource {
    /// The page a search is sent to, without the search words, or why there
    /// is none.
    pub fn endpoint(&self) -> Result<Url, String> {
        match self {
            SearchSource::Duckduckgo => {
                // The address is written above and can be read.
                Url::parse(DUCKDUCKGO_ENDPOINT)
                    .or(Err("the address of the search cannot be read".to_owned()))
            }
            SearchSource::Searxng(base) => {
                let mut u = base.clone();
                let path = format!("{}/search", u.path().trim_end_matches('/'));
                u.set_path(&path);
                u.set_query(None);
                u.set_fragment(None);
                Ok(u)
            }
            SearchSource::SearxngMissing => Err(
                "the search source is SearXNG, but no address is set. The user can type the address of the instance, or choose the default source, in Galamay's settings"
                    .into(),
            ),
        }
    }

    /// The address the request goes to, with the search words.
    pub fn request_url(&self, terms: &str) -> Result<Url, String> {
        let mut u = self.endpoint()?;
        {
            let mut q = u.query_pairs_mut();
            q.append_pair("q", terms);
            if matches!(self, SearchSource::Searxng(_)) {
                q.append_pair("format", "json");
            }
        }
        Ok(u)
    }

    /// The name of the source, for results and messages.
    pub fn name(&self) -> &'static str {
        match self {
            SearchSource::Duckduckgo => "DuckDuckGo",
            SearchSource::Searxng(_) | SearchSource::SearxngMissing => "SearXNG",
        }
    }
}

/// Reads the address of a SearXNG instance the user typed: an `http` or
/// `https` address with no credentials, query or fragment. A path is kept
/// (an instance may live under one).
pub fn parse_searxng_url(raw: &str) -> Result<Url, String> {
    let url = parse_url(raw)?;
    if url.query().is_some() || url.fragment().is_some() {
        return Err("the address of the instance has no ? or # part; write it as https://search.example.org".into());
    }
    Ok(url)
}

/// What the user set for the web tools, as the engine tells the node.
/// `Default` is everything off, so a node the engine has not configured
/// refuses the web tools.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WebPolicy {
    /// Whether the web tools work at all.
    pub enabled: bool,
    /// Whether the AI may reach addresses on this computer or network
    /// (never the cloud metadata address or link-local addresses).
    pub allow_local: bool,
    /// Hosts whose pages and other reads run without asking in Auto mode.
    pub read_hosts: Vec<String>,
    /// Hosts whose reads and changes run without asking in Auto mode.
    pub write_hosts: Vec<String>,
    /// Where `web.search` looks.
    pub search: SearchSource,
}

impl WebPolicy {
    fn reads_listed(&self, host: &str) -> bool {
        host_listed(host, &self.read_hosts) || host_listed(host, &self.write_hosts)
    }

    fn writes_listed(&self, host: &str) -> bool {
        host_listed(host, &self.write_hosts)
    }
}

/// Checks and writes one allow-list entry: a host name such as `docs.rs`, or
/// `*.docs.rs` for every host below it. An address (`10.0.0.1`), a name with
/// a scheme, port or path, or a name of this computer is refused.
pub fn clean_host_entry(entry: &str) -> Result<String, String> {
    let e = entry.trim().trim_end_matches('.').to_ascii_lowercase();
    let (star, name) = match e.strip_prefix("*.") {
        Some(rest) => (true, rest),
        None => (false, e.as_str()),
    };
    let bad = || {
        format!(
            "{entry:?} is not a host name. Write a name such as docs.rs, or *.docs.rs for every host below it."
        )
    };
    if name.is_empty() || name.len() > 253 || !name.contains('.') {
        return Err(bad());
    }
    let labels_ok = name.split('.').all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    if !labels_ok {
        return Err(bad());
    }
    // The last label of an address is a number; no name ends in one.
    if name
        .rsplit('.')
        .next()
        .is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(format!(
            "{entry:?} is an address, not a host name. Only names can be allowed."
        ));
    }
    if !matches!(classify_name(name), HostClass::Public) {
        return Err(format!(
            "{entry:?} is a name on this computer or a private network, which cannot be allowed here."
        ));
    }
    Ok(if star {
        format!("*.{name}")
    } else {
        name.to_owned()
    })
}

/// Whether `host` (as the URL parser writes it) is on `list`: the same name,
/// or, for an entry `*.x`, a name below `x`.
pub fn host_listed(host: &str, list: &[String]) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    list.iter().any(|e| match e.strip_prefix("*.") {
        Some(rest) => {
            h.len() > rest.len() + 1 && h.ends_with(rest) && {
                let cut = h.len() - rest.len();
                h.as_bytes()[cut - 1] == b'.'
            }
        }
        None => *e == h,
    })
}

// ---- addresses -----------------------------------------------------------

/// What kind of address a host or an IP number is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostClass {
    /// On the public internet, as far as the number or the name shows. A
    /// name still has to be resolved and each address checked.
    Public,
    /// On this computer or a private network: loopback, private ranges,
    /// shared (carrier grade) addresses and unique local addresses, or a
    /// name that means one. The user can allow these.
    Local(&'static str),
    /// Never reached: unspecified, link-local (which holds the cloud
    /// metadata address), multicast, broadcast, reserved and documentation
    /// ranges, and the metadata names.
    Never(&'static str),
}

const METADATA_NAMES: [&str; 6] = [
    "metadata",
    "metadata.google.internal",
    "metadata.goog",
    "instance-data",
    "instance-data.ec2.internal",
    "metadata.tencentyun.com",
];

/// Suffixes of names that are on a private network or this computer.
const LOCAL_SUFFIXES: [&str; 8] = [
    ".localhost",
    ".local",
    ".internal",
    ".lan",
    ".home.arpa",
    ".localdomain",
    ".intranet",
    ".corp",
];

/// What a host name means, before it is resolved.
pub fn classify_name(name: &str) -> HostClass {
    let d = name.trim_end_matches('.').to_ascii_lowercase();
    if d.is_empty() {
        return HostClass::Never("an empty name");
    }
    if METADATA_NAMES.contains(&d.as_str()) {
        return HostClass::Never("the name of a cloud metadata service");
    }
    if d == "localhost" {
        return HostClass::Local("this computer");
    }
    if LOCAL_SUFFIXES.iter().any(|s| d.ends_with(s)) {
        return HostClass::Local("a name on this computer or a private network");
    }
    if !d.contains('.') {
        return HostClass::Local("a name with no domain, which is a computer on a local network");
    }
    HostClass::Public
}

fn v4_class(a: Ipv4Addr) -> HostClass {
    let o = a.octets();
    match o {
        [0, ..] => HostClass::Never("the unspecified address"),
        [127, ..] => HostClass::Local("this computer"),
        [10, ..] => HostClass::Local("a private network address"),
        [172, b, ..] if (16..=31).contains(&b) => HostClass::Local("a private network address"),
        [192, 168, ..] => HostClass::Local("a private network address"),
        [100, 100, 100, 200] => HostClass::Never("a cloud metadata address"),
        [100, b, ..] if (64..=127).contains(&b) => {
            HostClass::Local("a shared (carrier grade) network address")
        }
        [169, 254, ..] => {
            HostClass::Never("a link-local address (the range of the cloud metadata address)")
        }
        [192, 0, 0, _] => HostClass::Never("a reserved address"),
        [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] => {
            HostClass::Never("a documentation address")
        }
        [192, 88, 99, _] => HostClass::Never("a reserved address"),
        [198, b, ..] if b == 18 || b == 19 => HostClass::Never("a benchmarking address"),
        [b, ..] if (224..=239).contains(&b) => HostClass::Never("a multicast address"),
        [255, 255, 255, 255] => HostClass::Never("the broadcast address"),
        [b, ..] if b >= 240 => HostClass::Never("a reserved address"),
        _ => HostClass::Public,
    }
}

fn v6_class(a: Ipv6Addr) -> HostClass {
    if a.is_unspecified() {
        return HostClass::Never("the unspecified address");
    }
    if a.is_loopback() {
        return HostClass::Local("this computer");
    }
    // `::ffff:a.b.c.d`: an IPv4 address in an IPv6 form.
    if let Some(v4) = a.to_ipv4_mapped() {
        return v4_class(v4);
    }
    let s = a.segments();
    let embedded = |hi: u16, lo: u16| {
        let h = hi.to_be_bytes();
        let l = lo.to_be_bytes();
        Ipv4Addr::new(h[0], h[1], l[0], l[1])
    };
    // `::a.b.c.d`, the old IPv4-compatible form: never a real address, so
    // what it hides decides, and a public one is refused too.
    if s[..6].iter().all(|x| *x == 0) {
        return match v4_class(embedded(s[6], s[7])) {
            HostClass::Public => HostClass::Never("an IPv4 address in a form nothing uses"),
            other => other,
        };
    }
    // 64:ff9b::/96 (NAT64) carries an IPv4 address in its last 32 bits.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6].iter().all(|x| *x == 0) {
        return v4_class(embedded(s[6], s[7]));
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1 {
        return HostClass::Never("a local-use translation address");
    }
    // 2002::/16 (6to4) carries one in bits 16 to 47.
    if s[0] == 0x2002 {
        return v4_class(embedded(s[1], s[2]));
    }
    // 2001::/32 (Teredo) hides one.
    if s[0] == 0x2001 && s[1] == 0 {
        return HostClass::Never("a tunnel address (Teredo)");
    }
    if s[0] == 0x2001 && s[1] == 0x0db8 {
        return HostClass::Never("a documentation address");
    }
    if s[0] & 0xfe00 == 0xfc00 {
        return HostClass::Local("a unique local address");
    }
    if s[0] & 0xffc0 == 0xfe80 {
        return HostClass::Never("a link-local address");
    }
    if s[0] & 0xffc0 == 0xfec0 {
        return HostClass::Never("a site-local address");
    }
    if s[0] & 0xff00 == 0xff00 {
        return HostClass::Never("a multicast address");
    }
    // Only 2000::/3 is global unicast; the rest is reserved or unassigned.
    if s[0] & 0xe000 != 0x2000 {
        return HostClass::Never("a reserved address");
    }
    HostClass::Public
}

/// What kind of address an IP number is.
pub fn classify_ip(ip: IpAddr) -> HostClass {
    match ip {
        IpAddr::V4(a) => v4_class(a),
        IpAddr::V6(a) => v6_class(a),
    }
}

/// What the parsed host of an address is.
pub fn classify_host(url: &Url) -> HostClass {
    match url.host() {
        None => HostClass::Never("an address with no host"),
        Some(Host::Ipv4(a)) => v4_class(a),
        Some(Host::Ipv6(a)) => v6_class(a),
        Some(Host::Domain(d)) => classify_name(d),
    }
}

/// Whether a resolved address may be connected to: public ones always,
/// local ones when `allow_local`, never the rest.
pub fn ip_allowed(ip: IpAddr, allow_local: bool) -> Result<(), String> {
    match classify_ip(ip) {
        HostClass::Public => Ok(()),
        HostClass::Local(_) if allow_local => Ok(()),
        HostClass::Local(what) => Err(format!("{ip} is {what}")),
        HostClass::Never(why) => Err(format!("{ip} is {why}")),
    }
}

/// Ports that are not web servers: connecting to them from here could talk
/// to mail, file sharing, databases and the like. Refused for names and
/// addresses on the internet (a local server may use any port).
fn restricted_port(p: u16) -> bool {
    matches!(
        p,
        1 | 7
            | 9
            | 11
            | 13
            | 15
            | 17
            | 19
            | 20
            | 21
            | 22
            | 23
            | 25
            | 37
            | 42
            | 43
            | 53
            | 69
            | 77
            | 79
            | 87
            | 95
            | 101..=104
            | 109..=111
            | 113
            | 115
            | 117
            | 119
            | 123
            | 135
            | 137
            | 139
            | 143
            | 161
            | 179
            | 389
            | 427
            | 465
            | 512..=515
            | 526
            | 530..=532
            | 540
            | 548
            | 554
            | 556
            | 563
            | 587
            | 601
            | 636
            | 989
            | 990
            | 993
            | 995
            | 1719
            | 1720
            | 1723
            | 2049
            | 3659
            | 4045
            | 5060
            | 5061
            | 6000
            | 6566
            | 6665..=6669
            | 6697
            | 10080
    )
}

/// Where a call goes, after the address passed the checks that need no
/// network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The host as the parser writes it, without brackets.
    pub host: String,
    /// The port.
    pub port: u16,
    /// What makes it local, when it is: the call needs the user's
    /// permission for local addresses and asks every time.
    pub local: Option<&'static str>,
}

/// Reads an address: only `http` and `https`, no user name or password in
/// it, no spaces, control characters or backslashes.
pub fn parse_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("the address is empty".into());
    }
    if raw.chars().count() > URL_MAX {
        return Err(format!("the address is longer than {URL_MAX} characters"));
    }
    if raw
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err("the address has a space, a control character or a backslash in it".into());
    }
    let url = Url::parse(raw).map_err(|e| format!("the address is not valid ({e})"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!(
            "only http and https addresses can be used, not {}:",
            url.scheme()
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(
            "the address has a user name or password in it; put a credential in a header instead"
                .into(),
        );
    }
    // An http or https address that could be read has a host.
    let host = url.host().is_some();
    host.then_some(url)
        .ok_or("the address has no host".to_owned())
}

/// The host of a parsed address as text, without brackets.
pub fn host_text(url: &Url) -> String {
    match url.host() {
        Some(Host::Domain(d)) => d.trim_end_matches('.').to_ascii_lowercase(),
        Some(Host::Ipv4(a)) => a.to_string(),
        Some(Host::Ipv6(a)) => a.to_string(),
        None => String::new(),
    }
}

/// Judges an address without the network: refuses what is never reachable,
/// and what is local unless `allow_local`. A name that passes may still
/// resolve to an address that does not; the engine checks that.
pub fn check_target(url: &Url, allow_local: bool) -> Result<Target, String> {
    let host = host_text(url);
    let port = url.port_or_known_default().unwrap_or(80);
    let local = match classify_host(url) {
        HostClass::Public => None,
        HostClass::Local(what) => Some(what),
        HostClass::Never(why) => {
            return Err(format!("{host} is {why}, so Galamay never connects to it"));
        }
    };
    if let Some(what) = local {
        if !allow_local {
            return Err(format!(
                "{host} is {what}. Galamay does not let the AI reach this computer or your network unless you allow local addresses in its settings"
            ));
        }
    } else if restricted_port(port) {
        return Err(format!(
            "port {port} is not used by web servers, so Galamay does not connect to it"
        ));
    }
    Ok(Target { host, port, local })
}

/// Whether two hosts are the same site for a redirect: the same name, or
/// the same name with or without a leading `www.`.
pub fn same_site(a: &str, b: &str) -> bool {
    let strip = |h: &str| {
        h.trim_end_matches('.')
            .trim_start_matches("www.")
            .to_owned()
    };
    strip(a).eq_ignore_ascii_case(&strip(b))
}

// ---- the call ------------------------------------------------------------

/// A web call, read from its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebCall {
    /// `web.fetch` (true) or `http.request` (false).
    pub fetch: bool,
    /// The method, in capitals.
    pub method: String,
    /// The address.
    pub url: Url,
    /// Headers the AI set, in the order given.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Option<String>,
    /// For `web.fetch`: where in the text to start, in characters.
    pub offset: u64,
}

impl WebCall {
    /// Whether the method only reads (GET or HEAD).
    pub fn reads(&self) -> bool {
        matches!(self.method.as_str(), "GET" | "HEAD")
    }
}

const METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// Headers the AI may not set: Galamay sets them, or they would change how
/// the request is framed.
const FORBIDDEN_HEADERS: [&str; 12] = [
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "upgrade",
    "te",
    "trailer",
    "expect",
    "keep-alive",
    "proxy-connection",
    "accept-encoding",
    "user-agent",
];

/// Whether a header or query name holds a secret, by its words.
pub fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase().replace(['-', '.'], "_");
    n.starts_with("proxy_")
        || [
            "auth",
            "cookie",
            "token",
            "secret",
            "password",
            "passwd",
            "pwd",
            "api_key",
            "apikey",
            "access_key",
            "private",
            "credential",
            "session",
            "signature",
            "sig",
            "jwt",
            "bearer",
            "csrf",
            "xsrf",
        ]
        .iter()
        .any(|w| n.contains(w))
}

fn only_keys(m: &Map<String, Value>, allowed: &[&str], tool: &str) -> Result<(), String> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!(
                "{tool} takes no argument named {}. Its arguments are {}",
                crate::text::quote(k, 32),
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn header_name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Reads the arguments of `web.fetch` or `http.request`.
pub fn parse_call(tool: &str, args: &Value) -> Result<WebCall, String> {
    let empty = Map::new();
    let m = match args {
        Value::Object(m) => m,
        Value::Null => &empty,
        _ => return Err(format!("the arguments of {tool} must be an object")),
    };
    let fetch = tool == FETCH_TOOL;
    if fetch {
        only_keys(m, &["url", "offset"], tool)?;
    } else {
        only_keys(m, &["method", "url", "headers", "body"], tool)?;
    }
    let url = match m.get("url") {
        Some(Value::String(s)) => parse_url(s)?,
        Some(_) => return Err("url must be text".into()),
        None => return Err("url is missing".into()),
    };
    if fetch {
        let offset = match m.get("offset") {
            None | Some(Value::Null) => 0,
            Some(v) => v
                .as_u64()
                .filter(|n| *n <= 100_000_000)
                .ok_or("offset must be a whole number from 0")?,
        };
        return Ok(WebCall {
            fetch,
            method: "GET".into(),
            url,
            headers: Vec::new(),
            body: None,
            offset,
        });
    }
    let method = match m.get("method") {
        Some(Value::String(s)) => s.trim().to_ascii_uppercase(),
        Some(_) => return Err("method must be text".into()),
        None => return Err("method is missing".into()),
    };
    if !METHODS.contains(&method.as_str()) {
        return Err(format!(
            "the method {} is not used here; the methods are {}",
            crate::text::quote(&method, 16),
            METHODS.join(", ")
        ));
    }
    let mut headers = Vec::new();
    match m.get("headers") {
        None | Some(Value::Null) => {}
        Some(Value::Object(h)) => {
            if h.len() > HEADERS_MAX {
                return Err(format!("at most {HEADERS_MAX} headers can be sent"));
            }
            for (k, v) in h {
                let Value::String(v) = v else {
                    return Err(format!(
                        "the value of header {} must be text",
                        crate::text::quote(k, 32)
                    ));
                };
                if !header_name_ok(k) {
                    return Err(format!(
                        "{} is not a valid header name",
                        crate::text::quote(k, 32)
                    ));
                }
                if FORBIDDEN_HEADERS.contains(&k.to_ascii_lowercase().as_str()) {
                    return Err(format!(
                        "the header {} is set by Galamay and cannot be given",
                        crate::text::quote(k, 32)
                    ));
                }
                if headers
                    .iter()
                    .any(|(n, _): &(String, String)| n.eq_ignore_ascii_case(k))
                {
                    return Err(format!(
                        "the header {} is given twice",
                        crate::text::quote(k, 32)
                    ));
                }
                if v.len() > 4_000 || v.chars().any(|c| c.is_control() && c != '\t') {
                    return Err(format!(
                        "the value of header {} is too long or has a control character",
                        crate::text::quote(k, 32)
                    ));
                }
                headers.push((k.clone(), v.clone()));
            }
        }
        Some(_) => return Err("headers must be an object of header names and text values".into()),
    }
    let body = match m.get("body") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.len() > BODY_MAX {
                return Err(format!("the body is longer than {BODY_MAX} bytes"));
            }
            Some(s.clone())
        }
        Some(_) => return Err("body must be text".into()),
    };
    if body.is_some() && matches!(method.as_str(), "GET" | "HEAD") {
        return Err(format!("a {method} request has no body"));
    }
    Ok(WebCall {
        fetch,
        method,
        url,
        headers,
        body,
        offset: 0,
    })
}

/// A `web.search` call, read from its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchCall {
    /// The search words, on one line.
    pub query: String,
    /// How many results to give, at most [`SEARCH_COUNT_MAX`].
    pub count: usize,
    /// Whether `count` was given above the most and lowered to it.
    pub count_lowered: bool,
    /// A domain to keep the results to.
    pub site: Option<String>,
}

impl SearchCall {
    /// The words sent to the search service: the query, and `site:` when a
    /// domain is asked for.
    pub fn terms(&self) -> String {
        match &self.site {
            Some(s) => format!("{} site:{s}", self.query),
            None => self.query.clone(),
        }
    }
}

/// Checks the domain of a `site` argument and writes it in its plain form:
/// a name such as `docs.rs`, no scheme, port, path or star.
pub fn clean_site(site: &str) -> Result<String, String> {
    let s = site.trim();
    let bad = || {
        format!(
            "site must be a domain name such as docs.rs, with no scheme, port or path, not {}",
            crate::text::quote(s, 64)
        )
    };
    if s.starts_with('*') {
        return Err(bad());
    }
    clean_host_entry(s).map_err(|_| bad())
}

/// Reads the arguments of `web.search`: `query`, and optionally `count`
/// (default 8, at most 20; more is lowered to 20) and `site`.
pub fn parse_search(args: &Value) -> Result<SearchCall, String> {
    let empty = Map::new();
    let m = match args {
        Value::Object(m) => m,
        Value::Null => &empty,
        _ => return Err(format!("the arguments of {SEARCH_TOOL} must be an object")),
    };
    only_keys(m, &["query", "count", "site"], SEARCH_TOOL)?;
    let query = match m.get("query") {
        Some(Value::String(s)) => s
            .split(|c: char| c.is_control() || c.is_whitespace())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        Some(_) => return Err("query must be text".into()),
        None => return Err("query is missing".into()),
    };
    if query.is_empty() {
        return Err("query is empty".into());
    }
    if query.chars().count() > QUERY_MAX {
        return Err(format!(
            "query is longer than {QUERY_MAX} characters; use fewer, more specific words"
        ));
    }
    let (count, count_lowered) = match m.get("count") {
        None | Some(Value::Null) => (SEARCH_COUNT_DEFAULT, false),
        Some(v) => {
            let n = v.as_u64().filter(|n| *n >= 1).ok_or_else(|| {
                format!("count must be a whole number from 1 to {SEARCH_COUNT_MAX}")
            })?;
            match usize::try_from(n) {
                Ok(n) if n <= SEARCH_COUNT_MAX => (n, false),
                _ => (SEARCH_COUNT_MAX, true),
            }
        }
    };
    let site = match m.get("site") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => Some(clean_site(s)?),
        Some(_) => return Err("site must be text".into()),
    };
    Ok(SearchCall {
        query,
        count,
        count_lowered,
        site,
    })
}

/// The search as the approval and the journal show it, as JSON: the page it
/// goes to (the host the user may allow), the words, the count and the site.
pub fn shown_search(call: &SearchCall, endpoint: &Url) -> Value {
    let mut v = json!({
        "url": shown_url(endpoint),
        "search": call.query,
        "count": call.count,
    });
    if let Some(s) = &call.site {
        v["site"] = json!(s);
    }
    v
}

/// The address as the approval and the journal show it: as the parser wrote
/// it, with no fragment (it is never sent), and with the value of any query
/// parameter whose name holds a secret masked.
pub fn shown_url(url: &Url) -> String {
    let mut u = url.clone();
    u.set_fragment(None);
    let Some(q) = u.query().map(str::to_owned) else {
        return u.to_string();
    };
    let masked: Vec<String> = q
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((k, _)) if secret_name(&percent_decode(k)) => format!("{k}={MASK_TEXT}"),
            _ => pair.to_owned(),
        })
        .collect();
    u.set_query(None);
    format!("{}?{}", u, masked.join("&"))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The call as the approval and the journal show it, as JSON: the method,
/// the address, the headers (a secret one masked) and the body's size.
pub fn shown_json(call: &WebCall) -> Value {
    if call.fetch {
        let mut v = json!({"method": "GET", "url": shown_url(&call.url)});
        if call.offset > 0 {
            v["offset"] = json!(call.offset);
        }
        return v;
    }
    let mut headers = Map::new();
    for (k, val) in &call.headers {
        let shown = if secret_name(k) {
            MASK_TEXT.to_owned()
        } else {
            val.clone()
        };
        headers.insert(k.clone(), Value::String(shown));
    }
    let mut v = json!({"method": call.method, "url": shown_url(&call.url)});
    if !headers.is_empty() {
        v["headers"] = Value::Object(headers);
    }
    if let Some(b) = &call.body {
        v["body_bytes"] = json!(b.len());
    }
    v
}

// ---- planning ------------------------------------------------------------

fn refused(req: &Request, summary: String, reason: String) -> PlanResult {
    PlanResult {
        planned: Planned {
            call_id: req.id.clone(),
            tool: req.tool.clone(),
            verdict: Verdict::Blocked,
            reason,
            kind: Some(Kind::External),
            reversible: false,
            summary,
            effects: Vec::new(),
            contents: None,
            tainted: false,
            moves_folder: false,
            always_asks: false,
            critical: false,
            auto_allow: false,
            auto_run: None,
            run: None,
            content: None,
            command: None,
            external: None,
        },
        action: None,
    }
}

impl Inner {
    /// Plans a call of `web.fetch`, `web.search` or `http.request`. It never runs without
    /// the user's say: it asks in every approval mode but Bypass, except
    /// that in Auto mode the host the user listed does not ask. A call to
    /// this computer or the network asks in every mode but Bypass, and only
    /// when the user allowed local addresses.
    pub(crate) fn plan_web(&self, req: &Request) -> PlanResult {
        let rough = crate::text::quote(&req.tool, 32);
        let policy = &self.web;
        if !policy.enabled {
            return refused(
                req,
                rough,
                "The user switched off the web tools in Galamay's settings.".into(),
            );
        }
        if req.tool == SEARCH_TOOL {
            return self.plan_search(req);
        }
        let call = match parse_call(&req.tool, &req.args) {
            Ok(c) => c,
            Err(e) => return refused(req, rough, format!("Nothing was sent: {e}.")),
        };
        let shown = shown_json(&call);
        let url_text = shown_url(&call.url);
        let target = match check_target(&call.url, policy.allow_local) {
            Ok(t) => t,
            Err(e) => {
                return refused(
                    req,
                    format!(
                        "{} {}",
                        call.method,
                        crate::text::cut_middle(&url_text, 200)
                    ),
                    format!("Nothing was sent: {e}."),
                );
            }
        };
        let local = target.local.is_some();
        let listed = if call.reads() {
            policy.reads_listed(&target.host)
        } else {
            policy.writes_listed(&target.host)
        };
        let auto_allow = !local && listed;
        let summary = if call.fetch {
            format!("Fetch {}", crate::text::cut_middle(&url_text, 300))
        } else {
            format!(
                "Send {} {}",
                call.method,
                crate::text::cut_middle(&url_text, 300)
            )
        };
        let reason = if let Some(what) = target.local {
            format!(
                "This reaches {}, {what}, which you allowed in Galamay's settings. A call to your own computer or network needs your approval, in every approval mode but Bypass.",
                crate::text::quote(&target.host, 64)
            )
        } else if auto_allow {
            format!(
                "This sends a request to {} on the internet. You allowed that host, so Auto mode runs it without asking; every other mode asks. Galamay cannot undo it.",
                crate::text::quote(&target.host, 64)
            )
        } else if call.reads() {
            format!(
                "This reads {} on the internet. It needs your approval unless the approval mode lets it run (Bypass, or Auto for a host you allowed).",
                crate::text::quote(&target.host, 64)
            )
        } else {
            format!(
                "This sends a {} request to {} on the internet, which can change something there, and Galamay cannot undo it. It needs your approval unless the approval mode lets it run (Bypass, or Auto for a host you allowed to change).",
                call.method,
                crate::text::quote(&target.host, 64)
            )
        };
        let tool = if call.fetch { "fetch" } else { "request" };
        external_plan(
            req,
            Shape {
                summary,
                reason,
                target: &target,
                shown,
                tool,
                read_only: call.reads(),
                destructive: call.method == "DELETE",
                auto_allow,
            },
        )
    }

    /// Plans a call of `web.search`. It asks like `web.fetch`: the host is
    /// the search service the user chose, so a host the user listed for
    /// reading runs in Auto mode, and an instance on this computer or
    /// network needs local addresses allowed and asks every time.
    fn plan_search(&self, req: &Request) -> PlanResult {
        let rough = crate::text::quote(&req.tool, 32);
        let policy = &self.web;
        let call = match parse_search(&req.args) {
            Ok(c) => c,
            Err(e) => return refused(req, rough, format!("Nothing was sent: {e}.")),
        };
        let summary = format!(
            "Search the web for \"{}\"",
            crate::text::quote(&call.query, 200)
        );
        let endpoint = match policy.search.endpoint() {
            Ok(u) => u,
            Err(e) => return refused(req, summary, format!("Nothing was sent: {e}.")),
        };
        let target = match check_target(&endpoint, policy.allow_local) {
            Ok(t) => t,
            Err(e) => {
                return refused(
                    req,
                    summary,
                    format!("Nothing was sent: the search service: {e}."),
                );
            }
        };
        let local = target.local.is_some();
        let auto_allow = !local && policy.reads_listed(&target.host);
        let host = crate::text::quote(&target.host, 64);
        let reason = if let Some(what) = target.local {
            format!(
                "This sends your search words to {host}, {what}, which you allowed in Galamay's settings. A call to your own computer or network needs your approval, in every approval mode but Bypass."
            )
        } else if auto_allow {
            format!(
                "This sends your search words to {host} on the internet. You allowed that host, so Auto mode runs it without asking; every other mode asks."
            )
        } else {
            format!(
                "This sends your search words to {host} on the internet and reads the results page. It needs your approval unless the approval mode lets it run (Bypass, or Auto for a host you allowed)."
            )
        };
        external_plan(
            req,
            Shape {
                summary,
                reason,
                target: &target,
                shown: shown_search(&call, &endpoint),
                tool: "search",
                read_only: true,
                destructive: false,
                auto_allow,
            },
        )
    }
}

/// What the plan of an external web call is made of.
struct Shape<'a> {
    summary: String,
    reason: String,
    target: &'a Target,
    shown: Value,
    tool: &'static str,
    read_only: bool,
    destructive: bool,
    auto_allow: bool,
}

/// The plan every web call has in common: it asks, taints the task and is
/// never undone.
fn external_plan(req: &Request, shape: Shape<'_>) -> PlanResult {
    let Shape {
        summary,
        reason,
        target,
        shown,
        tool,
        read_only,
        destructive,
        auto_allow,
    } = shape;
    let pretty = serde_json::to_string_pretty(&shown).unwrap_or_default();
    PlanResult {
        planned: Planned {
            call_id: req.id.clone(),
            tool: req.tool.clone(),
            verdict: Verdict::NeedsApproval,
            reason,
            kind: Some(Kind::External),
            reversible: false,
            summary,
            effects: vec![Effect {
                op: "call".into(),
                from: Some(format!("{}:{}", target.host, target.port)),
                to: None,
            }],
            contents: None,
            tainted: true,
            moves_folder: false,
            always_asks: target.local.is_some(),
            critical: false,
            auto_allow,
            auto_run: None,
            run: None,
            content: None,
            command: None,
            external: Some(galamay_protocol::wire::ExternalPreview {
                server: WEB_SERVER.into(),
                tool: tool.into(),
                arguments: pretty,
                complete: true,
                read_only,
                destructive,
            }),
        },
        action: Some(Action::External {
            server: WEB_SERVER.into(),
            tool: tool.into(),
            arguments: shown,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(s: &str) -> HostClass {
        classify_ip(s.parse().unwrap())
    }

    #[test]
    fn local_ranges_are_local_and_the_rest_is_never() {
        for ip in [
            "127.0.0.1",
            "127.255.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "100.64.0.1",
            "100.127.255.255",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::ffff:192.168.0.1",
            "::127.0.0.1",
            "::a00:1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "2002:c0a8:101::",
        ] {
            assert!(matches!(class(ip), HostClass::Local(_)), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "0.1.2.3",
            "169.254.169.254",
            "169.254.0.1",
            "100.100.100.200",
            "224.0.0.1",
            "239.255.255.250",
            "255.255.255.255",
            "240.0.0.1",
            "198.18.0.1",
            "192.0.2.1",
            "::",
            "fe80::1",
            "febf::1",
            "fec0::1",
            "ff02::1",
            "::ffff:169.254.169.254",
            "::ffff:0.0.0.0",
            "::169.254.169.254",
            "::8.8.8.8",
            "64:ff9b::a9fe:a9fe",
            "2001::1",
            "2001:db8::1",
            "fd00:ec2::254",
        ] {
            let c = class(ip);
            // fd00:ec2::254 is in fc00::/7: local, and refused by name in
            // `metadata_addresses_are_refused_even_when_local_is_allowed`.
            if ip == "fd00:ec2::254" {
                assert!(matches!(c, HostClass::Local(_)), "{ip}");
            } else {
                assert!(matches!(c, HostClass::Never(_)), "{ip}: {c:?}");
            }
        }
        for ip in [
            "8.8.8.8",
            "1.1.1.1",
            "93.184.216.34",
            "172.32.0.1",
            "172.15.255.255",
            "100.63.255.255",
            "100.128.0.1",
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
        ] {
            assert_eq!(class(ip), HostClass::Public, "{ip}");
        }
    }

    #[test]
    fn spellings_of_an_address_reach_the_same_class() {
        for u in [
            "http://127.0.0.1/",
            "http://2130706433/",
            "http://0x7f000001/",
            "http://0x7f.0.0.1/",
            "http://017700000001/",
            "http://0177.0.0.1/",
            "http://127.1/",
            "http://127.0.1/",
            "http://[::1]/",
            "http://[0:0:0:0:0:0:0:1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:7f00:1]/",
            "http://localhost/",
            "http://LOCALHOST./",
            "http://foo.localhost/",
            "http://10.0.0.1/",
            "http://167772161/",
            "http://0xa.0.0.1/",
            "http://192.168.1.1/",
            "http://3232235777/",
            "http://[::ffff:c0a8:101]/",
            "http://127.0.0.1.:8080/",
            "http://\u{ff11}\u{ff12}\u{ff17}.0.0.1/",
            "http://127\u{3002}0\u{3002}0\u{3002}1/",
        ] {
            let url = parse_url(u).unwrap_or_else(|e| panic!("{u}: {e}"));
            assert!(
                matches!(classify_host(&url), HostClass::Local(_)),
                "{u}: {:?}",
                classify_host(&url)
            );
            assert!(check_target(&url, false).is_err(), "{u}");
            assert!(check_target(&url, true).is_ok(), "{u}");
        }
        for u in [
            "http://169.254.169.254/latest/meta-data/",
            "http://2852039166/",
            "http://0xa9fea9fe/",
            "http://0xA9.0xFE.0xA9.0xFE/",
            "http://025177524776/",
            "http://[::ffff:169.254.169.254]/",
            "http://[::ffff:a9fe:a9fe]/",
            "http://[fe80::1]/",
            "http://0.0.0.0/",
            "http://0/",
            "http://[::]/",
            "http://metadata.google.internal/",
            "http://METADATA.GOOGLE.INTERNAL./",
            "http://100.100.100.200/",
            "http://255.255.255.255/",
            "http://224.0.0.1/",
        ] {
            let url = parse_url(u).unwrap_or_else(|e| panic!("{u}: {e}"));
            assert!(
                matches!(classify_host(&url), HostClass::Never(_)),
                "{u}: {:?}",
                classify_host(&url)
            );
            assert!(check_target(&url, false).is_err(), "{u}");
            assert!(
                check_target(&url, true).is_err(),
                "{u} is refused even when local addresses are allowed"
            );
        }
    }

    #[test]
    fn metadata_addresses_are_refused_even_when_local_is_allowed() {
        for ip in [
            "169.254.169.254",
            "169.254.170.2",
            "fe80::1",
            "100.100.100.200",
        ] {
            assert!(ip_allowed(ip.parse().unwrap(), true).is_err(), "{ip}");
        }
        assert!(ip_allowed("127.0.0.1".parse().unwrap(), true).is_ok());
        assert!(ip_allowed("127.0.0.1".parse().unwrap(), false).is_err());
        assert!(ip_allowed("8.8.8.8".parse().unwrap(), false).is_ok());
    }

    #[test]
    fn only_http_and_https_with_no_credentials() {
        for u in [
            "file:///etc/passwd",
            "file://C:/Windows/win.ini",
            "data:text/html,hi",
            "ftp://example.com/x",
            "gopher://example.com/",
            "javascript:alert(1)",
            "ws://example.com/",
            "wss://example.com/",
            "mailto:a@b.c",
            "about:blank",
            "blob:https://example.com/x",
            "http://user:pass@example.com/",
            "http://user@example.com/",
            "https://:pw@example.com/",
            "http://",
            "example.com/x",
            "//example.com/x",
            "",
            "   ",
            "http://exa mple.com/",
            "http://example.com/a\tb",
            "http://example.com\\@127.0.0.1/",
            "http://example.com/\u{0}",
            "http://1.2.3.4.5/",
            "http://[::1/",
            "http://exa%00mple.com/",
        ] {
            assert!(parse_url(u).is_err(), "{u:?} must be refused");
        }
        assert!(parse_url("  https://example.com/a?b=c#d  ").is_ok());
        assert!(parse_url("HTTP://EXAMPLE.COM").is_ok());
        let long = format!("https://example.com/{}", "a".repeat(URL_MAX));
        assert!(parse_url(&long).is_err());
    }

    #[test]
    fn tricks_in_the_address_do_not_change_the_host() {
        let host = |u: &str| host_text(&parse_url(u).unwrap());
        assert_eq!(host("http://example.com#@127.0.0.1/"), "example.com");
        assert_eq!(host("http://example.com?@127.0.0.1/"), "example.com");
        assert_eq!(host("http://example.com/@127.0.0.1/"), "example.com");
        assert_eq!(host("http://EXAMPLE.com./"), "example.com");
        // A name that merely contains an address is a name.
        assert_eq!(
            host("http://127.0.0.1.example.com/"),
            "127.0.0.1.example.com"
        );
        assert!(matches!(
            classify_host(&parse_url("http://127.0.0.1.example.com/").unwrap()),
            HostClass::Public
        ));
    }

    #[test]
    fn secret_names_and_urls_are_masked() {
        let u =
            parse_url("https://api.example.com/v1?q=cats&api_key=abc123&Token=zzz#frag").unwrap();
        assert_eq!(
            shown_url(&u),
            format!("https://api.example.com/v1?q=cats&api_key={MASK_TEXT}&Token={MASK_TEXT}")
        );
        let c = parse_call(
            REQUEST_TOOL,
            &json!({"method": "post", "url": "https://x.example.com/a", "body": "12345",
                    "headers": {"Authorization": "Bearer abc", "Cookie": "s=1", "X-Api-Key": "k",
                                "Content-Type": "application/json", "Proxy-Authorization": "p"}}),
        )
        .unwrap();
        let shown = shown_json(&c).to_string();
        for secret in ["Bearer abc", "s=1", "\"k\"", "\"p\""] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("application/json"));
        assert!(shown.contains("\"body_bytes\":5"));
        assert!(shown.contains(MASK_TEXT));
    }

    #[test]
    fn arguments_are_checked() {
        let bad = |tool: &str, v: Value| parse_call(tool, &v).unwrap_err();
        assert!(bad(FETCH_TOOL, json!({})).contains("url"));
        assert!(bad(FETCH_TOOL, json!({"url": 5})).contains("text"));
        assert!(
            bad(
                FETCH_TOOL,
                json!({"url": "https://a.example.com", "method": "POST"})
            )
            .contains("method")
        );
        assert!(
            bad(
                FETCH_TOOL,
                json!({"url": "https://a.example.com", "offset": -1})
            )
            .contains("offset")
        );
        assert!(bad(REQUEST_TOOL, json!({"url": "https://a.example.com"})).contains("method"));
        assert!(
            bad(
                REQUEST_TOOL,
                json!({"url": "https://a.example.com", "method": "TRACE"})
            )
            .contains("TRACE")
        );
        assert!(
            bad(
                REQUEST_TOOL,
                json!({"url": "https://a.example.com", "method": "GET", "body": "x"})
            )
            .contains("no body")
        );
        for h in [
            "Host",
            "content-length",
            "Transfer-Encoding",
            "Connection",
            "User-Agent",
            "Accept-Encoding",
            "Upgrade",
        ] {
            let e = bad(
                REQUEST_TOOL,
                json!({"url": "https://a.example.com", "method": "GET", "headers": {h: "x"}}),
            );
            assert!(e.contains("set by Galamay"), "{h}: {e}");
        }
        for (k, v) in [
            ("X-A\r\nB", "x"),
            ("X-A", "x\r\nHost: evil"),
            ("X A", "x"),
            ("", "x"),
        ] {
            let h = json!({"url": "https://a.example.com", "method": "GET", "headers": {k: v}});
            assert!(parse_call(REQUEST_TOOL, &h).is_err(), "{k:?} {v:?}");
        }
        let many: Map<String, Value> = (0..=HEADERS_MAX)
            .map(|i| (format!("X-{i}"), json!("v")))
            .collect();
        assert!(
            bad(
                REQUEST_TOOL,
                json!({"url": "https://a.example.com", "method": "GET", "headers": many})
            )
            .contains("at most")
        );
        let body = "x".repeat(BODY_MAX + 1);
        assert!(
            bad(
                REQUEST_TOOL,
                json!({"url": "https://a.example.com", "method": "POST", "body": body})
            )
            .contains("body")
        );
        let ok = parse_call(
            REQUEST_TOOL,
            &json!({"url": "https://a.example.com/x", "method": "put", "body": "{}"}),
        )
        .unwrap();
        assert_eq!(ok.method, "PUT");
        assert!(!ok.reads());
        assert!(
            parse_call(
                FETCH_TOOL,
                &json!({"url": "https://a.example.com", "offset": 8000})
            )
            .unwrap()
            .fetch
        );
    }

    #[test]
    fn ports_that_are_not_web_servers_are_refused_but_a_local_server_may_use_any() {
        for u in [
            "http://example.com:22/",
            "https://example.com:25/",
            "http://example.com:6667/",
            "http://example.com:5432/x",
        ] {
            let url = parse_url(u).unwrap();
            let r = check_target(&url, true);
            assert!(r.is_ok() == (url.port() == Some(5432)), "{u}: {r:?}");
        }
        assert!(check_target(&parse_url("http://127.0.0.1:22/").unwrap(), true).is_ok());
        assert!(check_target(&parse_url("https://example.com:8443/").unwrap(), false).is_ok());
    }

    #[test]
    fn host_lists_match_names_not_addresses() {
        let list = vec!["docs.rs".to_owned(), "*.example.org".to_owned()];
        assert!(host_listed("docs.rs", &list));
        assert!(host_listed("DOCS.RS.", &list));
        assert!(!host_listed("evil-docs.rs", &list));
        assert!(!host_listed("docs.rs.evil.com", &list));
        assert!(!host_listed("sub.docs.rs", &list));
        assert!(host_listed("a.example.org", &list));
        assert!(host_listed("a.b.example.org", &list));
        assert!(!host_listed("example.org", &list));
        assert!(!host_listed("badexample.org", &list));
        assert_eq!(clean_host_entry(" Docs.RS ").unwrap(), "docs.rs");
        assert_eq!(clean_host_entry("*.Example.org").unwrap(), "*.example.org");
        for bad in [
            "",
            "docs",
            "https://docs.rs",
            "docs.rs/x",
            "docs.rs:80",
            "10.0.0.1",
            "127.0.0.1",
            "*.",
            "*",
            "localhost",
            "a.local",
            "x.localhost",
            "a b.com",
            "-a.com",
            "a..com",
            "metadata.google.internal",
            "[::1]",
            "1.2.3.4",
        ] {
            assert!(clean_host_entry(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_redirect_may_stay_on_the_same_site() {
        assert!(same_site("example.com", "www.example.com"));
        assert!(same_site("www.example.com", "example.com"));
        assert!(same_site("Example.com", "example.com."));
        assert!(!same_site("example.com", "example.org"));
        assert!(!same_site("example.com", "evil-example.com"));
        assert!(!same_site("a.example.com", "example.com"));
    }
}

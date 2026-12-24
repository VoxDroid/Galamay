//! Signing in to a tool server that asks for it (OAuth 2.1, the code flow
//! with PKCE). Only the user starts a sign-in, in the desktop app: nothing
//! from the link, the AI, the control server or a tool server can.
//!
//! The tokens are kept in `mcp-signin.json` in the data folder, which no
//! tool may read, apart from the servers' settings that the app's window
//! shows. A token is sent only as `Authorization: Bearer` to the address of
//! the server it was made for, and is removed from anything that server
//! sends back before Galamay uses it.

mod listener;
mod protocol;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use super::config::{McpConfig, Transport};
use crate::web::net::Resolve;
use listener::Listener;
use protocol::{ClientCreds, Found, Net, TokenFailure, Tokens};

/// The file in the data folder.
pub const MCP_SIGNIN_FILE: &str = "mcp-signin.json";
/// How long the browser may take to come back.
const WAIT: Duration = Duration::from_secs(300);
/// Old tokens remembered so they are still taken out of what a server sends.
const SEEN: usize = 8;

/// Whether a server needs a sign-in and how that stands, for the desktop
/// app. It never holds a token.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SignInView {
    /// `not_needed`, `needed`, `waiting` (for the browser), `signed_in` or
    /// `failed`.
    pub state: &'static str,
    /// Whether a sign-in is kept, so that "Sign out" has something to do.
    pub stored: bool,
    /// The host signed in at, or waited for.
    pub host: String,
    /// What the sign-in allows, as the service names it.
    pub scopes: Vec<String>,
    /// Why the last sign-in failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What the user is shown before the browser opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignInPlan {
    /// The host the browser opens.
    pub host: String,
    /// Every host that takes part and is not the page's own.
    pub other_hosts: Vec<PlanHost>,
    /// Those of them that are neither above nor below the page's host. When
    /// there are any, the page is on one host and the access goes to another,
    /// and the sign-in starts only with the user's yes to that.
    pub apart: Vec<String>,
    /// What the access is valid for, when that is more than this server.
    pub resource_wider: Option<String>,
    /// The tool server's own host.
    pub server_host: String,
    /// Whether they differ.
    pub other_host: bool,
    /// Whether the service registers Galamay by itself. When it does not,
    /// the user types a client ID.
    pub registers: bool,
    /// The client ID typed before, if any.
    pub client_id: String,
    /// The address to give the service for a client the user registers
    /// there; any port.
    pub redirect_address: String,
    /// What Galamay will ask for.
    pub scopes: Vec<String>,
}

/// A host of a sign-in that is not the one the browser opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanHost {
    /// `issuer`, `tokens`, `registration` or `sign_out`.
    pub role: &'static str,
    pub host: String,
}

/// Which of the addresses in `others` are on another host than `page`, and
/// which of those hosts are apart from it.
fn hosts_beside(page: &url::Url, others: &[(&'static str, &str)]) -> (Vec<PlanHost>, Vec<String>) {
    let shown = protocol::shown_host(page);
    let (mut other, mut apart) = (Vec::new(), Vec::new());
    for (role, address) in others {
        let url = url::Url::parse(address).ok();
        // One that cannot be read counts as apart.
        let host = url
            .as_ref()
            .map_or_else(|| (*address).to_owned(), protocol::shown_host);
        if host == shown {
            continue;
        }
        if !url.is_some_and(|u| protocol::related(page, &u)) && !apart.contains(&host) {
            apart.push(host.clone());
        }
        other.push(PlanHost { role, host });
    }
    (other, apart)
}

impl Found {
    fn hosts(&self) -> (Vec<PlanHost>, Vec<String>) {
        let mut others = vec![
            ("issuer", self.issuer.as_str()),
            ("tokens", self.token_endpoint.as_str()),
        ];
        others.extend(
            self.registration_endpoint
                .as_deref()
                .map(|a| ("registration", a)),
        );
        others.extend(self.revocation_endpoint.as_deref().map(|a| ("sign_out", a)));
        hosts_beside(&self.authorization.url, &others)
    }
}

/// What is kept on disk. No `Debug` on these: they hold secrets.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    servers: BTreeMap<String, Record>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    /// The address of the tool server this was made for.
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<OwnClient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<Grant>,
}

/// A client the user registered at the service.
#[derive(Clone, Serialize, Deserialize)]
struct OwnClient {
    /// The path of the address the browser comes back to.
    path: String,
    /// The authorization server it belongs to; its secret goes nowhere else.
    issuer: String,
    #[serde(default)]
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Grant {
    /// Which sign-in this is, so a late renewal of an older one is dropped.
    id: String,
    issuer: String,
    resource: String,
    token_endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revocation_endpoint: Option<String>,
    client: ClientCreds,
    access: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh: Option<String>,
    /// When to renew the token, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_at: Option<u64>,
    #[serde(default)]
    scopes: Vec<String>,
}

/// What a plan found, kept until the user goes on, so that the browser opens
/// the host that was shown.
struct Plan {
    url: String,
    found: Found,
    /// Judges and reaches the addresses of this sign-in.
    net: Net,
}

struct Attempt {
    url: String,
    host: String,
    /// Dropping it ends the wait.
    _cancel: oneshot::Sender<()>,
}

/// What is known of one server only while Galamay runs.
#[derive(Default)]
struct Session {
    /// One renewal at a time.
    renew: Arc<tokio::sync::Mutex<()>>,
    plan: Option<Arc<Plan>>,
    /// Goes up with every sign-in begun or cancelled.
    attempt: u64,
    waiting: Option<Attempt>,
    /// The address and why the last sign-in failed.
    failed: Option<(String, String)>,
    /// Secrets that were in use.
    seen: Vec<String>,
}

#[derive(Default)]
struct State {
    saved: Saved,
    sessions: HashMap<String, Session>,
}

impl State {
    fn record(&self, name: &str, url: &str) -> Option<&Record> {
        self.saved.servers.get(name).filter(|r| r.url == url)
    }

    fn grant(&self, name: &str, url: &str) -> Option<&Grant> {
        self.record(name, url)?.grant.as_ref()
    }

    fn session(&mut self, name: &str) -> &mut Session {
        self.sessions.entry(name.to_owned()).or_default()
    }

    /// Remembers the secrets of `name` before they are replaced or dropped.
    fn remember(&mut self, name: &str) {
        let mut secrets = Vec::new();
        if let Some(r) = self.saved.servers.get(name) {
            if let Some(g) = &r.grant {
                secrets.push(g.access.clone());
                secrets.extend(g.refresh.clone());
                secrets.extend(g.client.secret.clone());
            }
        }
        let seen = &mut self.session(name).seen;
        seen.extend(secrets);
        let over = seen.len().saturating_sub(SEEN);
        seen.drain(..over);
    }
}

struct Inner {
    dir: PathBuf,
    resolver: Arc<dyn Resolve>,
    wait: Mutex<Duration>,
    /// Told when a state the app shows has changed.
    changed: mpsc::UnboundedSender<()>,
    state: Mutex<State>,
}

/// The sign-ins of every tool server.
#[derive(Clone)]
pub(crate) struct SignIns {
    inner: Arc<Inner>,
}

fn now() -> u64 {
    u64::try_from(crate::taskstore::now_ms() / 1_000).unwrap_or(0)
}

fn told(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// `count` random bytes as text for an address. `dir` is the data folder of
/// the sign-ins they are for.
fn random(dir: &Path, count: usize) -> Result<String, String> {
    let mut bytes = vec![0u8; count];
    galamay_node::fault::at("signin.random", dir)
        .map_err(told)
        .and_then(|()| crate::secure::fill_random(&mut bytes).map_err(told))
        .map(|()| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// The address of a server that is reached over the network.
pub(crate) fn address_of(t: &Transport) -> Option<&str> {
    match t {
        Transport::Http { url, .. } | Transport::WebSocket { url, .. } => Some(url),
        Transport::Stdio { .. } => None,
    }
}

/// When a token that lasts `secs` is renewed: a minute before its end, or
/// half way through a shorter life.
fn refresh_at(secs: Option<u64>) -> Option<u64> {
    secs.map(|s| now().saturating_add(s - (s / 2).min(60)))
}

/// Writes the file: a temporary file that only this user may read, where the
/// system has such a setting, then a rename.
fn write(dir: &Path, saved: &Saved) -> Result<(), String> {
    let path = dir.join(MCP_SIGNIN_FILE);
    let tmp = dir.join(format!("{MCP_SIGNIN_FILE}.tmp"));
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    serde_json::to_vec_pretty(saved)
        .map_err(std::io::Error::from)
        .and_then(|bytes| options.open(&tmp).and_then(|mut f| f.write_all(&bytes)))
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("the sign-in could not be saved ({e})"))
}

/// Replaces every secret in every text of `v`.
fn blank(v: &mut Value, secrets: &[String]) {
    let clean = |s: &mut String| {
        for secret in secrets {
            if s.contains(secret.as_str()) {
                *s = s.replace(secret.as_str(), "[masked]");
            }
        }
    };
    match v {
        Value::String(s) => clean(s),
        Value::Array(list) => list.iter_mut().for_each(|x| blank(x, secrets)),
        Value::Object(map) => {
            let keys_hold = map
                .keys()
                .any(|k| secrets.iter().any(|s| k.contains(s.as_str())));
            if keys_hold {
                *map = std::mem::take(map)
                    .into_iter()
                    .map(|(mut k, x)| {
                        clean(&mut k);
                        (k, x)
                    })
                    .collect();
            }
            map.values_mut().for_each(|x| blank(x, secrets));
        }
        _ => {}
    }
}

impl SignIns {
    /// Reads the file. One that cannot be read gives no sign-ins and a
    /// warning.
    pub(crate) fn open(
        dir: &Path,
        resolver: Arc<dyn Resolve>,
        changed: mpsc::UnboundedSender<()>,
    ) -> (SignIns, Option<String>) {
        let path = dir.join(MCP_SIGNIN_FILE);
        let (saved, warning) = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Saved::default(), None),
            read => match read
                .ok()
                .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            {
                Some(s) => (s, None),
                // The reason is left out: it can quote the file.
                None => (
                    Saved::default(),
                    Some(format!(
                        "The sign-ins to tool servers in {} could not be read; sign in again.",
                        path.display()
                    )),
                ),
            },
        };
        let inner = Inner {
            dir: dir.to_path_buf(),
            resolver,
            wait: Mutex::new(WAIT),
            changed,
            state: Mutex::new(State {
                saved,
                sessions: HashMap::new(),
            }),
        };
        (
            SignIns {
                inner: Arc::new(inner),
            },
            warning,
        )
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn signal(&self) {
        let _ = self.inner.changed.send(());
    }

    #[cfg(test)]
    fn set_wait(&self, wait: Duration) {
        *self
            .inner
            .wait
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = wait;
    }

    fn wait(&self) -> Duration {
        *self
            .inner
            .wait
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn net(&self, url: &str) -> Result<Net, String> {
        Net::new(url, self.inner.resolver.clone())
    }

    /// What one connection to `name` at `url` uses.
    pub(crate) fn auth(&self, name: &str, url: &str) -> Arc<Auth> {
        Arc::new(Auth {
            signin: Some((self.clone(), name.to_owned(), url.to_owned())),
            refused: Mutex::new(None),
        })
    }

    /// How the sign-in of `name` at `url` stands; `needed` says the server
    /// refused the connection or a call.
    pub(crate) fn view(&self, name: &str, url: &str, needed: bool) -> SignInView {
        let st = self.state();
        let grant = st.grant(name, url);
        let session = st.sessions.get(name);
        let waiting = session
            .and_then(|s| s.waiting.as_ref())
            .filter(|a| a.url == url);
        let failed = session
            .and_then(|s| s.failed.as_ref())
            .filter(|f| f.0 == url);
        let mut view = SignInView {
            state: "not_needed",
            stored: grant.is_some(),
            ..SignInView::default()
        };
        if let Some(g) = grant {
            view.host = url::Url::parse(&g.issuer)
                .map(|u| protocol::shown_host(&u))
                .unwrap_or_default();
            view.scopes = g.scopes.clone();
            view.state = "signed_in";
        }
        if needed {
            view.state = "needed";
        }
        if let Some((_, why)) = failed {
            view.state = "failed";
            view.error = Some(why.clone());
        }
        if let Some(a) = waiting {
            view.state = "waiting";
            view.host.clone_from(&a.host);
        }
        view
    }

    fn fail(&self, name: &str, url: &str, why: &str) {
        self.state().session(name).failed = Some((url.to_owned(), why.to_owned()));
        self.signal();
    }

    /// Finds out where the server signs in, for the user to read before the
    /// browser opens. `challenge` is what it answered with its 401.
    pub(crate) async fn plan(
        &self,
        name: &str,
        url: &str,
        challenge: &[String],
    ) -> Result<SignInPlan, String> {
        let net = self.net(url)?;
        let found = match protocol::discover(&net, challenge).await {
            Ok(f) => f,
            Err(e) => {
                self.fail(name, url, &e);
                return Err(e);
            }
        };
        let fresh = format!("/signin/{}", random(&self.inner.dir, 16)?);
        let plan = {
            let mut st = self.state();
            let record = st
                .saved
                .servers
                .entry(name.to_owned())
                .or_insert_with(|| Record {
                    url: url.to_owned(),
                    own: None,
                    grant: None,
                });
            if record.url != url {
                *record = Record {
                    url: url.to_owned(),
                    own: None,
                    grant: None,
                };
            }
            // A client typed for another service is forgotten.
            let own = match &record.own {
                Some(o) if o.issuer == found.issuer => o.clone(),
                _ => OwnClient {
                    path: fresh,
                    issuer: found.issuer.clone(),
                    id: String::new(),
                    secret: None,
                },
            };
            record.own = Some(own.clone());
            write(&self.inner.dir, &st.saved)?;
            let host = protocol::shown_host(&found.authorization.url);
            let server_host = net.server_host();
            let (other_hosts, apart) = found.hosts();
            let plan = SignInPlan {
                other_host: host != server_host,
                host,
                server_host,
                other_hosts,
                apart,
                resource_wider: found.wider.then(|| found.resource.clone()),
                registers: found.registration_endpoint.is_some(),
                client_id: own.id,
                redirect_address: format!("http://127.0.0.1{}", own.path),
                scopes: found.scopes.clone(),
            };
            let session = st.session(name);
            session.failed = None;
            session.plan = Some(Arc::new(Plan {
                url: url.to_owned(),
                found,
                net: net.clone(),
            }));
            plan
        };
        self.signal();
        Ok(plan)
    }

    /// Begins the sign-in that was planned: waits on this computer for the
    /// answer and gives the address for the browser. `accept_apart` is the
    /// user's yes to a page on one host and access that goes to another.
    /// `done` runs after a sign-in that worked.
    pub(crate) async fn start(
        &self,
        name: &str,
        url: &str,
        client_id: Option<&str>,
        client_secret: Option<&str>,
        accept_apart: bool,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<String, String> {
        let plan = self
            .state()
            .sessions
            .get(name)
            .and_then(|s| s.plan.clone())
            .filter(|p| p.url == url)
            .ok_or_else(|| "Start the sign-in again.".to_string())?;
        if !accept_apart && !plan.found.hosts().1.is_empty() {
            return Err(
                "The page and the access are on different hosts, and you have not said yes to that. Press Sign in again."
                    .into(),
            );
        }
        self.cancel(name);
        let attempt = self.state().session(name).attempt;
        match self.begin(name, url, &plan, client_id, client_secret).await {
            Ok((authorize, flow, listener)) => {
                let (cancel, cancelled) = oneshot::channel();
                {
                    let mut st = self.state();
                    let session = st.session(name);
                    // Cancelled, signed out or changed meanwhile.
                    if session.attempt != attempt {
                        return Err("The sign-in was cancelled.".into());
                    }
                    session.failed = None;
                    session.waiting = Some(Attempt {
                        url: url.to_owned(),
                        host: protocol::shown_host(&plan.found.authorization.url),
                        _cancel: cancel,
                    });
                }
                self.signal();
                let (me, name) = (self.clone(), name.to_owned());
                let wait = self.wait();
                tokio::spawn(async move {
                    let work = flow.finish(listener, wait);
                    tokio::select! {
                        got = work => {
                            if me.finished(&name, attempt, &flow, got) {
                                done();
                            }
                        }
                        _ = cancelled => {}
                    }
                });
                Ok(authorize)
            }
            Err(e) => {
                self.fail(name, url, &e);
                Err(e)
            }
        }
    }

    async fn begin(
        &self,
        name: &str,
        url: &str,
        plan: &Arc<Plan>,
        client_id: Option<&str>,
        client_secret: Option<&str>,
    ) -> Result<(String, Arc<Flow>, Listener), String> {
        let found = &plan.found;
        let typed = |s: Option<&str>| {
            s.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let (id, secret) = (typed(client_id), typed(client_secret));
        if [&id, &secret]
            .into_iter()
            .flatten()
            .any(|s| !protocol::plain_token(s))
        {
            return Err("A client ID and secret have no spaces and only plain characters.".into());
        }
        let (own_creds, path) = match id {
            Some(id) => {
                let mut st = self.state();
                let own = st
                    .saved
                    .servers
                    .get_mut(name)
                    .filter(|r| r.url == url)
                    .and_then(|r| r.own.as_mut())
                    .filter(|o| o.issuer == found.issuer)
                    .ok_or("Start the sign-in again.")?;
                // An empty secret keeps the one typed before for this ID.
                let secret = secret.or_else(|| own.secret.clone().filter(|_| own.id == id));
                own.id.clone_from(&id);
                own.secret.clone_from(&secret);
                let path = own.path.clone();
                write(&self.inner.dir, &st.saved)?;
                let creds = ClientCreds {
                    id,
                    secret,
                    secret_in_form: found.secret_in_form,
                };
                (Some(creds), path)
            }
            None => (None, format!("/signin/{}", random(&self.inner.dir, 16)?)),
        };
        // The client the user typed, or where one is registered.
        let client = own_creds
            .map(Ok)
            .or_else(|| found.registration_endpoint.as_ref().map(Err))
            .ok_or_else(|| {
                "This service does not register programs by itself. Type a client ID from it."
                    .to_string()
            })?;
        let listener = Listener::bind(path).await?;
        let redirect_uri = listener.redirect_uri();
        let creds = match client {
            Ok(typed) => typed,
            Err(endpoint) => {
                protocol::register(&plan.net, endpoint, &redirect_uri, &found.scopes).await?
            }
        };
        let state = random(&self.inner.dir, 32)?;
        let verifier = random(&self.inner.dir, 32)?;
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(crate::secure::sha256(verifier.as_bytes()));
        let mut authorize = found.authorization.url.clone();
        {
            let mut query = authorize.query_pairs_mut();
            query
                .append_pair("response_type", "code")
                .append_pair("client_id", &creds.id)
                .append_pair("redirect_uri", &redirect_uri)
                .append_pair("state", &state)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("resource", &found.resource);
            if !found.scopes.is_empty() {
                query.append_pair("scope", &found.scopes.join(" "));
            }
        }
        let flow = Arc::new(Flow {
            plan: plan.clone(),
            creds,
            state,
            verifier,
            redirect_uri,
        });
        Ok((authorize.into(), flow, listener))
    }

    /// Keeps what a sign-in came to. Whether it worked and was kept.
    fn finished(&self, name: &str, attempt: u64, flow: &Flow, got: Result<Tokens, String>) -> bool {
        let worked = {
            let mut st = self.state();
            let session = st.session(name);
            if session.attempt != attempt || session.waiting.take().is_none() {
                return false;
            }
            session.plan = None;
            let kept = got.and_then(|tokens| self.keep(&mut st, name, flow, tokens));
            match kept {
                Ok(()) => true,
                Err(why) => {
                    st.session(name).failed = Some((flow.plan.url.clone(), why));
                    false
                }
            }
        };
        self.signal();
        worked
    }

    fn keep(&self, st: &mut State, name: &str, flow: &Flow, t: Tokens) -> Result<(), String> {
        let found = &flow.plan.found;
        let grant = Grant {
            id: random(&self.inner.dir, 16)?,
            issuer: found.issuer.clone(),
            resource: found.resource.clone(),
            token_endpoint: found.token_endpoint.clone(),
            revocation_endpoint: found.revocation_endpoint.clone(),
            client: flow.creds.clone(),
            access: t.access,
            refresh: t.refresh,
            refresh_at: refresh_at(t.expires_in),
            scopes: t.scopes.unwrap_or_else(|| found.scopes.clone()),
        };
        st.remember(name);
        let record = st
            .saved
            .servers
            .get_mut(name)
            .filter(|r| r.url == flow.plan.url)
            .ok_or("the server was changed while signing in")?;
        let before = record.grant.replace(grant);
        if let Err(e) = write(&self.inner.dir, &st.saved) {
            st.saved
                .servers
                .entry(name.to_owned())
                .and_modify(|r| r.grant = before);
            return Err(e);
        }
        Ok(())
    }

    /// Stops waiting for the browser.
    pub(crate) fn cancel(&self, name: &str) {
        {
            let mut st = self.state();
            let session = st.session(name);
            session.attempt += 1;
            session.waiting = None;
        }
        self.signal();
    }

    /// Deletes the tokens of `name` and asks the service to end them. The
    /// sentence returned says what could not be done there.
    pub(crate) async fn sign_out(&self, name: &str, url: &str) -> Result<Option<String>, String> {
        self.cancel(name);
        let renew = self.state().session(name).renew.clone();
        // A renewal under way ends first, so what it got is ended too.
        let _one = renew.lock().await;
        let grant = {
            let mut st = self.state();
            st.remember(name);
            let session = st.session(name);
            session.failed = None;
            session.plan = None;
            let grant = st
                .saved
                .servers
                .get_mut(name)
                .filter(|r| r.url == url)
                .and_then(|r| {
                    if let Some(own) = &mut r.own {
                        own.secret = None;
                    }
                    r.grant.take()
                });
            write(&self.inner.dir, &st.saved)?;
            grant
        };
        self.signal();
        let Some(g) = grant else {
            return Ok(None);
        };
        let Some(endpoint) = &g.revocation_endpoint else {
            return Ok(Some(
                "Signed out here. The service gives no address to end the sign-in there.".into(),
            ));
        };
        let net = self.net(url)?;
        let mut ended = true;
        if let Some(refresh) = &g.refresh {
            ended &= protocol::revoke(&net, endpoint, &g.client, refresh, "refresh_token").await;
        }
        ended &= protocol::revoke(&net, endpoint, &g.client, &g.access, "access_token").await;
        Ok((!ended).then(|| {
            "Signed out here. The service did not confirm that it ended the sign-in there.".into()
        }))
    }

    /// Drops everything kept for a server that was removed or whose address
    /// was changed.
    pub(crate) fn retain(&self, config: &McpConfig) -> Result<(), String> {
        let kept = |name: &str, url: &str| {
            config
                .servers
                .iter()
                .any(|s| s.name == name && address_of(&s.transport) == Some(url))
        };
        let mut st = self.state();
        for (name, session) in &mut st.sessions {
            if session
                .waiting
                .as_ref()
                .is_some_and(|a| !kept(name, &a.url))
            {
                session.waiting = None;
                session.attempt += 1;
            }
            if session.plan.as_ref().is_some_and(|p| !kept(name, &p.url)) {
                session.plan = None;
                session.attempt += 1;
            }
            if session.failed.as_ref().is_some_and(|f| !kept(name, &f.0)) {
                session.failed = None;
            }
        }
        let before = st.saved.servers.len();
        st.saved.servers.retain(|name, r| kept(name, &r.url));
        if st.saved.servers.len() != before {
            write(&self.inner.dir, &st.saved)?;
        }
        Ok(())
    }

    /// The token to send to `name` at `url`, renewed when it is about to
    /// end.
    async fn bearer(&self, name: &str, url: &str) -> Option<String> {
        {
            let st = self.state();
            let g = st.grant(name, url)?;
            if g.refresh_at.is_none_or(|at| now() < at) {
                return Some(g.access.clone());
            }
        }
        self.renew(name, url, None).await
    }

    /// A new token, or the one that now replaces `rejected` or is about to
    /// end. One renewal runs at a time; it goes on when the caller gives up,
    /// since the service may have replaced the renewal token already.
    async fn renew(&self, name: &str, url: &str, rejected: Option<&str>) -> Option<String> {
        let renew = self.state().session(name).renew.clone();
        let one = renew.lock_owned().await;
        let grant = self.state().grant(name, url)?.clone();
        let fine = match rejected {
            Some(used) => grant.access != used,
            None => grant.refresh_at.is_none_or(|at| now() < at),
        };
        if fine {
            return Some(grant.access);
        }
        let Some(refresh) = grant.refresh.clone() else {
            if rejected.is_none() {
                return Some(grant.access);
            }
            self.drop_grant(name, url, &grant.id);
            return None;
        };
        let (me, name, url) = (self.clone(), name.to_owned(), url.to_owned());
        let rejected = rejected.is_some();
        tokio::spawn(async move {
            let _one = one;
            let net = me.net(&url).ok()?;
            let got = protocol::token(
                &net,
                &grant.token_endpoint,
                &grant.client,
                &grant.resource,
                &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
            )
            .await;
            match got {
                Ok(t) => me.renewed(&name, &url, &grant.id, t),
                Err(TokenFailure::Refused(_)) => {
                    me.drop_grant(&name, &url, &grant.id);
                    None
                }
                Err(TokenFailure::Other(_)) => (!rejected).then_some(grant.access),
            }
        })
        .await
        .ok()
        .flatten()
    }

    fn renewed(&self, name: &str, url: &str, id: &str, t: Tokens) -> Option<String> {
        let mut st = self.state();
        st.remember(name);
        let g = st
            .saved
            .servers
            .get_mut(name)
            .filter(|r| r.url == url)?
            .grant
            .as_mut()
            .filter(|g| g.id == id)?;
        g.access.clone_from(&t.access);
        if t.refresh.is_some() {
            g.refresh = t.refresh;
        }
        g.refresh_at = refresh_at(t.expires_in);
        if let Some(s) = t.scopes {
            g.scopes = s;
        }
        // Kept in memory even when the file cannot be written.
        let _ = write(&self.inner.dir, &st.saved);
        Some(t.access)
    }

    fn drop_grant(&self, name: &str, url: &str, id: &str) {
        {
            let mut st = self.state();
            st.remember(name);
            let Some(r) = st.saved.servers.get_mut(name).filter(|r| r.url == url) else {
                return;
            };
            if r.grant.as_ref().is_none_or(|g| g.id != id) {
                return;
            }
            r.grant = None;
            let _ = write(&self.inner.dir, &st.saved);
        }
        self.signal();
    }

    /// Takes this server's secrets out of what it sent.
    fn scrub(&self, name: &str, v: &mut Value) {
        let secrets = {
            let st = self.state();
            let mut list = st
                .sessions
                .get(name)
                .map(|s| s.seen.clone())
                .unwrap_or_default();
            if let Some(r) = st.saved.servers.get(name) {
                if let Some(g) = &r.grant {
                    list.push(g.access.clone());
                    list.extend(g.refresh.clone());
                    list.extend(g.client.secret.clone());
                }
                list.extend(r.own.as_ref().and_then(|o| o.secret.clone()));
            }
            // A very short one would blank ordinary words.
            list.retain(|s| s.len() >= 8);
            list
        };
        if !secrets.is_empty() {
            blank(v, &secrets);
        }
    }
}

/// One sign-in between the browser opening and its answer.
struct Flow {
    plan: Arc<Plan>,
    creds: ClientCreds,
    state: String,
    verifier: String,
    redirect_uri: String,
}

impl Flow {
    async fn finish(&self, listener: Listener, wait: Duration) -> Result<Tokens, String> {
        let found = &self.plan.found;
        let answer = tokio::time::timeout(wait, listener.answer(&self.state))
            .await
            .map_err(|_| {
                format!(
                    "no answer came from the browser within {} minutes",
                    WAIT.as_secs() / 60
                )
            })??;
        let right_issuer = match &answer.iss {
            Some(iss) => *iss == found.issuer,
            None => !found.iss_required,
        };
        if !right_issuer {
            return Err(
                "the answer in the browser did not come from the authorization server asked".into(),
            );
        }
        let code = answer.code?;
        protocol::token(
            &self.plan.net,
            &found.token_endpoint,
            &self.creds,
            &found.resource,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &self.redirect_uri),
                ("code_verifier", &self.verifier),
            ],
        )
        .await
        .map_err(TokenFailure::words)
    }
}

/// What one connection to a server uses to prove who the user is.
pub(crate) struct Auth {
    signin: Option<(SignIns, String, String)>,
    /// The `WWW-Authenticate` of a request the server turned away with 401.
    refused: Mutex<Option<Vec<String>>>,
}

impl Auth {
    /// A connection with no sign-in.
    pub(crate) fn none() -> Arc<Auth> {
        Arc::new(Auth {
            signin: None,
            refused: Mutex::new(None),
        })
    }

    /// The token to send, if the user signed in.
    pub(crate) async fn bearer(&self) -> Option<String> {
        let (signins, name, url) = self.signin.as_ref()?;
        signins.bearer(name, url).await
    }

    /// The server answered 401 to `used`: another token to try once.
    pub(crate) async fn rejected(&self, used: Option<&str>) -> Option<String> {
        let (signins, name, url) = self.signin.as_ref()?;
        let used = used?;
        signins
            .renew(name, url, Some(used))
            .await
            .filter(|t| t != used)
    }

    /// Records a 401 that stayed.
    pub(crate) fn note_refused(&self, headers: &hyper::HeaderMap) {
        let list = headers
            .get_all(hyper::header::WWW_AUTHENTICATE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter(|v| v.len() <= 4_096)
            .take(4)
            .map(str::to_owned)
            .collect();
        *self
            .refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(list);
    }

    /// What the server answered with its 401, when it did.
    pub(crate) fn refused(&self) -> Option<Vec<String>> {
        self.refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The server took a request: an earlier refusal does not count.
    pub(crate) fn accepted(&self) {
        *self
            .refused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Takes the user's tokens out of a message of the server.
    pub(crate) fn scrub(&self, v: &mut Value) {
        if let Some((signins, name, _)) = &self.signin {
            signins.scrub(name, v);
        }
    }
}

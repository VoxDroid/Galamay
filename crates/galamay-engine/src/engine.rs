//! The [`Engine`] handle: the plain Rust API for the desktop app.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use galamay_node::allow::{CommandRule, RuleDraft};
use galamay_node::{Access, JournalEntry, Node, RecoveryReport, Scope, ScopeRemoval, UndoReport};
use galamay_protocol::text::{FolderAccess, GrantedFolder};
use galamay_protocol::wire::{
    ApprovalMode, Card, DecidedCall, PathStyle, Remember, SiteEntry, TabId,
};

use crate::frames::MAX_INSTRUCTIONS_CHARS;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::attach::{AttachStore, AttachmentSettings};
use crate::callstore::CallStore;
use crate::chatctl::{ChatAccess, ChatControls, PendingPlan};
use crate::config::{EngineConfig, FIRST_PORT, LAST_PORT};
use crate::control::{Control, ControlCtx, ControlEndpoint, ControlSettings};
use crate::core::{
    Api, Auto, AutoRequest, ChatView, Core, CoreMsg, EngineStatus, LiveTask, PendingApproval,
    ProgramRequest, Unattended,
};
use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::link;
use crate::mcp::config::McpConfig;
use crate::mcp::oauth::SignInPlan;
use crate::mcp::{Mcp, ServerStatus};
use crate::modestore::ModeStore;
use crate::pairing::{PAIRING_CODE_TTL, Pairing};
use crate::probe::{ProbeAnswer, ProbeReport};
use crate::procs::{OutputPage, ProcessInfo, ProcessSettings, Procs};
use crate::rules::CommandRules;
use crate::safety::SafetySettings;
use crate::schedule::ScheduleDraft;
use crate::shared::{KILL_UNPAIRED, Shared};
use crate::sites::{SiteSettings, SiteSize};
use crate::taskstore::{TaskStore, TaskSummary, summaries};
use crate::toolserver::{ProgramInfo, ToolServer, ToolServerStatus};
use crate::unattended::Store;
use galamay_protocol::access::AccessLevel;

/// The longest message a user may write about a process, in characters.
pub const MAX_PROCESS_NOTE_CHARS: usize = 2_000;

/// A pairing code for the user to type into the extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    /// Six digits.
    pub code: String,
    /// How long it stays valid.
    pub expires_in: Duration,
}

/// The running engine: the link server, the harness and the node.
///
/// Start it with [`Engine::start`] and end it with [`Engine::stop`]. Every
/// method can be called while the engine serves the extension.
pub struct Engine {
    shared: Arc<Shared>,
    node: Arc<Node>,
    core_tx: mpsc::Sender<CoreMsg>,
    core: JoinHandle<()>,
    accept: JoinHandle<()>,
    reaper: JoinHandle<()>,
    shutdown: watch::Sender<bool>,
    recovery: RecoveryReport,
    warnings: Vec<String>,
    procs: Procs,
    mcp: Mcp,
    web: crate::web::Web,
    servers: JoinHandle<()>,
    dir: std::path::PathBuf,
    attach_settings: std::sync::Mutex<AttachmentSettings>,
    prompts: crate::prompts::Prompts,
    my_commands: crate::mycommands::MyCommands,
    /// The user's hooks.
    hooks: crate::hooks::Hooks,
    /// The user's roles.
    roles: crate::roles::Roles,
    safety_settings: Arc<std::sync::Mutex<SafetySettings>>,
    rules: CommandRules,
    control_settings: Arc<std::sync::Mutex<ControlSettings>>,
    control: Box<Control>,
    tools: Box<ToolServer>,
    chats: ChatControls,
    site_settings: std::sync::Mutex<SiteSettings>,
    /// The AI's task lists, shared with the core and its jobs.
    todos: crate::todo::Todos,
}

/// Seconds since 1970.
pub(crate) fn now_secs() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
    .unwrap_or(0)
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("port", &self.shared.port)
            .finish_non_exhaustive()
    }
}

/// The instruction block for the granted folders (section 5), with the
/// home folder written as `~` when `home` is given.
pub(crate) fn instructions_for(
    scopes: &[Scope],
    home: Option<&Path>,
    servers: &[galamay_protocol::text::ServerCatalogue],
    web_on: bool,
    extras: &galamay_protocol::extras::ExtraTools,
) -> String {
    let folders: Vec<GrantedFolder> = scopes
        .iter()
        .map(|s| GrantedFolder {
            path: match home {
                Some(h) => galamay_node::home_as_tilde(&s.path, h),
                None => s.path.clone(),
            },
            access: match s.access {
                Access::Read => FolderAccess::ReadOnly,
                Access::ReadWrite => FolderAccess::ReadWrite,
            },
            commands: s.commands && s.access == Access::ReadWrite,
        })
        .collect();
    let commands_on = folders.iter().any(|f| f.commands);
    galamay_protocol::text::instruction_block_with(
        &galamay_protocol::tools::shown_tools_with(
            commands_on,
            !servers.is_empty(),
            web_on,
            extras,
        ),
        &folders,
        servers,
    )
}

/// Why a grant, or a wider one, was taken back.
fn too_many_folders() -> EngineError {
    EngineError::Refused(format!(
        "Galamay cannot grant more folders: the list of granted folders it gives the AI \
         would be longer than {MAX_INSTRUCTIONS_CHARS} characters. Remove a folder you no \
         longer need, or grant a folder that holds several of them."
    ))
}

/// Whether commands are on for some granted read and write folder.
fn commands_on(scopes: &[Scope]) -> bool {
    scopes
        .iter()
        .any(|s| s.commands && s.access == Access::ReadWrite)
}

/// Runs a step of the engine on `data` that may block, on a thread of its
/// own. A step that gives no answer (it panicked, or the runtime is going
/// away) reads as a stopped engine.
async fn blocking<T: Send + 'static>(
    data: &Path,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, EngineError> {
    let ran = match galamay_node::fault::at("engine.step", data) {
        Ok(()) => tokio::task::spawn_blocking(f)
            .await
            .map_err(std::io::Error::other),
        Err(e) => Err(e),
    };
    ran.map_err(|_| EngineError::Stopped)
}

/// [`blocking`] for a step that can fail by itself.
async fn step<T, E>(
    data: &Path,
    f: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, EngineError>
where
    T: Send + 'static,
    E: Send + 'static,
    EngineError: From<E>,
{
    blocking(data, f)
        .await
        .and_then(|done| done.map_err(EngineError::from))
}

/// Binds `port` on the loopback, or else the first free port of `usual`.
/// Returns the listener and its port.
async fn bind(
    port: Option<u16>,
    usual: std::ops::RangeInclusive<u16>,
) -> Result<(TcpListener, u16), EngineError> {
    if let Some(p) = port {
        return TcpListener::bind(("127.0.0.1", p))
            .await
            // Port 0 is one the system picks.
            .and_then(|l| l.local_addr().map(|a| (l, a.port())))
            .map_err(|e| EngineError::Bind {
                port: p,
                message: e.to_string(),
            });
    }
    for p in usual {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", p)).await {
            return Ok((l, p));
        }
    }
    Err(EngineError::NoPort)
}

/// The `PATH` a server program is started with: without the folders the AI may
/// write to. None once the node is gone.
fn server_path(node: &std::sync::Weak<Node>) -> Option<String> {
    let node = node.upgrade()?;
    node.server_path().ok().and_then(|p| p.into_string().ok())
}

/// After each change in the connected servers' tools, tells the node and
/// sends the instruction block anew.
async fn watch_servers(
    mut changed: mpsc::UnboundedReceiver<()>,
    dir: std::path::PathBuf,
    node: Arc<Node>,
    mcp: Mcp,
    shared: Arc<Shared>,
    core_tx: mpsc::Sender<CoreMsg>,
) {
    while changed.recv().await.is_some() {
        while changed.try_recv().is_ok() {}
        let tools = mcp.external_tools();
        let blocked = mcp.blocked_servers();
        let signed_out = mcp.signin_servers();
        let failed = mcp.failed_servers();
        let n = node.clone();
        let scopes = step(&dir, move || {
            n.set_external_tools(tools)
                .and_then(|()| n.set_blocked_servers(blocked))
                .and_then(|()| n.set_signin_servers(signed_out))
                .and_then(|()| n.set_failed_servers(failed))
                .and_then(|()| n.scopes())
        })
        .await;
        let Ok(scopes) = scopes else {
            continue;
        };
        let extras = node.extra_tools().unwrap_or_default();
        let web_on = shared.web.get().is_none_or(|w| w.settings().enabled);
        let instructions = instructions_for(
            &scopes,
            shared.ai_home.as_deref(),
            &mcp.catalogue(),
            web_on,
            &extras,
        );
        shared.workstyle.set_roots(&scopes);
        let _ = core_tx
            .send(CoreMsg::Api(Api::ScopesChanged {
                instructions,
                commands_on: commands_on(&scopes),
            }))
            .await;
        shared.emit(EngineEvent::ServersChanged {});
    }
}

impl Engine {
    /// Opens the node on the data folder (running its recovery), loads the
    /// pairing record, binds `127.0.0.1` and starts serving.
    pub async fn start(cfg: EngineConfig) -> Result<Engine, EngineError> {
        let dir = cfg.data_dir.clone();
        std::fs::create_dir_all(&dir).map_err(|e| {
            EngineError::Io(format!(
                "the data folder {} could not be created: {e}",
                dir.display()
            ))
        })?;
        // Looked at before the node opens, which makes the journal: only a
        // data folder never used takes the first mode. Anything of the
        // journal's name, or a folder that cannot be looked at, was used.
        let journal = dir.join("journal.db");
        let first_warning = (cfg.first_mode > ApprovalMode::Manual
            && crate::modestore::never_there(&journal))
        .then(|| crate::modestore::first_start(&dir, cfg.first_mode))
        .flatten();
        let mut opts = cfg.node_options.clone();
        if opts.git.is_none() {
            opts.git = Some(crate::gitrun::runner());
        }
        let open_dir = dir.clone();
        let extra_settings = crate::extras::load(&dir);
        let (node, recovery) = step(&dir, move || {
            Node::open_with(open_dir, opts).and_then(|(node, recovery)| {
                node.set_extra_tools(extra_settings)
                    .map(|()| (node, recovery))
            })
        })
        .await?;
        let node = Arc::new(node);
        let n = node.clone();
        let scopes = step(&dir, move || n.scopes()).await?;
        let ai_home = cfg
            .home_as_tilde
            .then(|| cfg.node_options.home.clone())
            .flatten();
        let (changed_tx, changed_rx) = mpsc::unbounded_channel();
        // Held weakly: the servers must not keep the data folder open.
        let n = Arc::downgrade(&node);
        let server_path: crate::mcp::ServerPath = Arc::new(move || server_path(&n));
        let (mcp, mcp_warning) = Mcp::open_on(&dir, &cfg.app_version, changed_tx, server_path);
        let attach_settings = AttachmentSettings::load(&dir);
        let (prompts, prompts_warning) =
            crate::prompts::Prompts::open(&crate::prompts::PROMPTS, &dir);
        let (roles, roles_warning) = crate::roles::Roles::open(&crate::roles::ROLES, &dir);
        let (my_commands, commands_warning) =
            crate::mycommands::MyCommands::open(&crate::mycommands::COMMANDS, &dir);
        let (hooks, hooks_warning) = crate::hooks::Hooks::open(&dir);
        let hook_runner = Arc::new(crate::hooks::HookRunner::new(hooks.clone()));
        node.set_call_hooks(hook_runner.clone());
        let safety_settings = SafetySettings::load(&dir);
        let control_settings = ControlSettings::load(&dir);
        let (rules, rules_warning) = CommandRules::open(&dir);
        let (web_settings, web_warning) = crate::web::WebSettings::load(&dir);
        let instructions = instructions_for(
            &scopes,
            ai_home.as_deref(),
            &mcp.catalogue(),
            web_settings.enabled,
            &extra_settings,
        );
        let workstyle = crate::workstyle::WorkStyle::open(&dir, ai_home.clone());
        workstyle.set_roots(&scopes);
        {
            let (ws, n) = (workstyle.clone(), node.clone());
            blocking(&dir, move || ws.refresh_node(&n)).await?;
        }

        let (pairing, warning) = Pairing::load(&dir);
        let (task_store, task_warnings) = TaskStore::open(&dir);
        let (call_store, call_warnings) = CallStore::open(&dir);
        let (mode_store, mode, mode_warning) = ModeStore::open(&dir);
        let (listener, port) = bind(cfg.port, FIRST_PORT..=LAST_PORT).await?;

        let (events, _) = broadcast::channel(1024);
        let shared = Arc::new(
            Shared::new(
                cfg.clock.clone(),
                cfg.limits.clone(),
                port,
                cfg.app_version.clone(),
                pairing,
                task_store,
                events,
            )
            .with_ai_home(ai_home)
            .with_extension_version(cfg.extension_version.clone())
            .with_workstyle(workstyle),
        );
        let web = crate::web::Web::new(web_settings, &cfg.app_version);
        let _ = shared.web.set(web.clone());
        let (n, policy) = (node.clone(), web.policy());
        step(&dir, move || n.set_web_policy(policy)).await?;
        let cfg_elevated = cfg.elevated;
        let p_dir = dir.clone();
        let p_shared = shared.clone();
        let p_node = node.clone();
        let (procs, procs_warning) = blocking(&dir, move || {
            Procs::open(&p_dir, p_shared, p_node, cfg_elevated)
        })
        .await?;
        let (core_tx, core_rx) = mpsc::channel(256);
        let (shutdown, shutdown_rx) = watch::channel(false);
        // The access level of each chat and the size of a result for each
        // site (sections 5 and 7): the user's, changed only through the
        // methods of this handle.
        let (chats, chats_warning) = ChatControls::open(&dir, Some(shared.clone()));
        let (site_settings, sites_warning) = SiteSettings::load(&dir);
        let (unattended, unattended_warning) = Store::open(&dir);

        let todos = crate::todo::Todos::open(&dir);
        let core = tokio::spawn(
            Core::new(
                shared.clone(),
                node.clone(),
                core_rx,
                cfg.tick,
                instructions,
                call_store,
                (mode_store, mode),
                (procs.clone(), commands_on(&scopes)),
                (
                    mcp.clone(),
                    AttachStore::default(),
                    (attach_settings, safety_settings),
                    todos.clone(),
                ),
            )
            .with_controls(chats.clone(), site_settings.clone())
            .with_rules(rules.clone())
            .with_prompts(prompts.clone())
            .with_my_commands(my_commands.clone())
            .with_hooks(hook_runner)
            .with_extras(crate::extras::ExtraState::new(cfg.extras.clone()))
            .with_automatic(Auto::new(unattended))
            .run(),
        );
        // A change in the servers' tools: the node learns the new list, and
        // the instruction block is sent again when its text changed.
        let servers = tokio::spawn(watch_servers(
            changed_rx,
            dir.clone(),
            node.clone(),
            mcp.clone(),
            shared.clone(),
            core_tx.clone(),
        ));
        let accept = tokio::spawn(link::accept_loop(
            shared.clone(),
            listener,
            core_tx.clone(),
            shutdown_rx.clone(),
        ));
        let reaper = tokio::spawn(link::reaper(shared.clone(), cfg.tick, shutdown_rx));

        shared.emit(EngineEvent::Listening { port });
        if !recovery.is_empty() {
            shared.emit(EngineEvent::Recovered {
                report: recovery.clone(),
            });
        }
        let safety_settings = Arc::new(std::sync::Mutex::new(safety_settings));
        let control_settings_shared = Arc::new(std::sync::Mutex::new(control_settings));
        let control = Box::new(Control::new(
            Arc::new(ControlCtx::new(
                shared.clone(),
                node.clone(),
                core_tx.clone(),
                procs.clone(),
                control_settings_shared.clone(),
                safety_settings.clone(),
            )),
            dir.clone(),
        ));
        // A file left by an earlier run names a server that is gone.
        control.remove_stale();
        let tools = Box::new(ToolServer::new(
            shared.clone(),
            core_tx.clone(),
            dir.clone(),
        ));
        let mut control_warning = None;
        if control_settings.enabled {
            if let Err(e) = control.apply(true).await {
                control_warning = Some(e.to_string());
            }
        }
        let tools_warning = tools.start_if_enabled().await;
        let warnings: Vec<String> = warning
            .into_iter()
            .chain(task_warnings)
            .chain(call_warnings)
            .chain(first_warning)
            .chain(mode_warning)
            .chain(procs_warning)
            .chain(chats_warning)
            .chain(sites_warning)
            .chain(unattended_warning)
            .chain(rules_warning)
            .chain(prompts_warning)
            .chain(commands_warning)
            .chain(hooks_warning)
            .chain(web_warning)
            .chain(roles_warning)
            .chain(mcp_warning)
            .chain(control_warning)
            .chain(tools_warning)
            .collect();
        for message in &warnings {
            shared.emit(EngineEvent::Warning {
                message: message.clone(),
            });
        }
        Ok(Engine {
            shared,
            node,
            core_tx,
            core,
            accept,
            reaper,
            shutdown,
            recovery,
            warnings,
            procs,
            mcp,
            web,
            servers,
            dir,
            attach_settings: std::sync::Mutex::new(attach_settings),
            prompts,
            my_commands,
            hooks,
            roles,
            safety_settings,
            rules,
            control_settings: control_settings_shared,
            control,
            tools,
            chats,
            site_settings: std::sync::Mutex::new(site_settings),
            todos,
        })
    }

    /// The port the link listens on.
    pub fn port(&self) -> u16 {
        self.shared.port
    }

    /// How this system writes paths: the value the engine sends the
    /// extension in `welcome.path_style`, so both apps show paths alike.
    /// For display only; no path in the API or on the wire changes because
    /// of it.
    pub fn path_style(&self) -> PathStyle {
        PathStyle::native()
    }

    /// What the node's recovery found when the engine started. It was also
    /// emitted as [`EngineEvent::Recovered`], but before anyone could
    /// subscribe, so read it here.
    pub fn recovery(&self) -> &RecoveryReport {
        &self.recovery
    }

    /// Warnings from the start, such as a damaged pairing record or one of
    /// an earlier version that has to be paired again. They were also
    /// emitted as [`EngineEvent::Warning`], but before anyone could
    /// subscribe, so read them here.
    pub fn start_warnings(&self) -> &[String] {
        &self.warnings
    }

    /// A new subscription to the engine's events.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.shared.events.subscribe()
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Api) -> Result<T, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.core_tx
            .send(CoreMsg::Api(make(tx)))
            .await
            .map_err(|_| EngineError::Stopped)?;
        rx.await.map_err(|_| EngineError::Stopped)
    }

    /// The engine's state: port, connection, pairing, open tasks.
    pub async fn status(&self) -> Result<EngineStatus, EngineError> {
        self.ask(|reply| Api::Status { reply }).await
    }

    // Scheduled messages and process updates (section 12). Only the desktop
    // app calls these: they send text into a chat with nobody there, so
    // nothing of the extension or the control server reaches them.

    /// The scheduled messages and the chats with process updates.
    pub async fn unattended(&self) -> Result<Unattended, EngineError> {
        self.ask(|reply| Api::Auto(AutoRequest::Get { reply }))
            .await
    }

    /// How many ticks have run: a test waits for the next one instead of
    /// for a while, which is never long enough on a busy computer.
    #[doc(hidden)]
    pub async fn automatic_ticks(&self) -> Result<u64, EngineError> {
        self.ask(|reply| Api::Auto(AutoRequest::Ticks { reply }))
            .await
    }

    /// Makes or changes a scheduled message; returns its id.
    pub async fn save_schedule(&self, draft: ScheduleDraft) -> Result<String, EngineError> {
        self.ask(|reply| Api::Auto(AutoRequest::Save { draft, reply }))
            .await?
    }

    /// Removes a scheduled message.
    pub async fn remove_schedule(&self, id: &str) -> Result<(), EngineError> {
        let id = id.to_owned();
        self.ask(|reply| Api::Auto(AutoRequest::Remove { id, reply }))
            .await?
    }

    /// Pauses a scheduled message, or lets it go on from now.
    pub async fn pause_schedule(&self, id: &str, paused: bool) -> Result<(), EngineError> {
        let id = id.to_owned();
        self.ask(|reply| Api::Auto(AutoRequest::Pause { id, paused, reply }))
            .await?
    }

    /// Sends a scheduled message now, under the same rules as at its time.
    /// Returns once the page has said what became of it.
    pub async fn run_schedule_now(&self, id: &str) -> Result<(), EngineError> {
        let id = id.to_owned();
        self.ask(|reply| Api::Auto(AutoRequest::RunNow { id, reply }))
            .await?
    }

    /// Switches on or off telling the AI in `chat` of processes that ended
    /// while the user is away.
    pub async fn set_away_updates(&self, chat: &str, on: bool) -> Result<(), EngineError> {
        let chat = chat.to_owned();
        self.ask(|reply| Api::Auto(AutoRequest::SetAway { chat, on, reply }))
            .await?
    }

    // A second chat given part of the work (section 13). Only the desktop
    // app calls these.

    /// Lets the AI in `chat` ask other chats, or no longer.
    pub async fn set_may_ask(&self, chat: &str, on: bool) -> Result<(), EngineError> {
        let chat = chat.to_owned();
        self.ask(|reply| {
            Api::Auto(AutoRequest::SetHelp {
                chat,
                takes: false,
                on,
                reply,
            })
        })
        .await?
    }

    /// Lets `chat` take work from other chats, or no longer.
    pub async fn set_takes_work(&self, chat: &str, on: bool) -> Result<(), EngineError> {
        let chat = chat.to_owned();
        self.ask(|reply| {
            Api::Auto(AutoRequest::SetHelp {
                chat,
                takes: true,
                on,
                reply,
            })
        })
        .await?
    }

    /// Every chat's task list (`todo.write`), with the chat's site and
    /// title, the most recently written first.
    pub async fn todo_lists(&self) -> Result<Vec<crate::todo::TodoList>, EngineError> {
        self.ask(|reply| Api::TodoLists { reply }).await
    }

    /// The AI's running watches on files and folders (`fs.watch`), with the
    /// chat's site and title, the newest first.
    pub async fn watches(&self) -> Result<Vec<crate::watch::WatchInfo>, EngineError> {
        self.ask(|reply| Api::WatchList { reply }).await
    }

    /// The user's Stop for one watch.
    pub async fn stop_watch(&self, id: &str) -> Result<(), EngineError> {
        let id = id.to_owned();
        self.ask(|reply| Api::WatchStop { id, reply }).await?
    }

    /// Starts pairing (section 2): a new six-digit code valid for 120
    /// seconds and one use. Any earlier code is void: its `pairing_closed`
    /// event (cause `replaced`) comes before this code's `pairing_opened`.
    pub fn start_pairing(&self) -> Result<PairingCode, EngineError> {
        let code = self.shared.pairing().start(self.shared.now());
        self.shared.report_pairing_ends();
        let code = code?;
        self.shared.emit(EngineEvent::PairingOpened {
            expires_in_secs: PAIRING_CODE_TTL.as_secs(),
        });
        Ok(PairingCode {
            code,
            expires_in: PAIRING_CODE_TTL,
        })
    }

    /// Ends a running pairing lock (after several wrong codes) early.
    /// Returns whether one was running. Only the app calls this; the link
    /// and the control server have no message for it.
    pub fn unlock_pairing(&self) -> bool {
        let was = self.shared.pairing().unlock(self.shared.now());
        if was {
            self.shared.emit(EngineEvent::PairingUnlocked);
        }
        was
    }

    /// Voids the active pairing code. Returns whether one was active.
    pub fn cancel_pairing(&self) -> bool {
        let was = self.shared.pairing().cancel(self.shared.now());
        self.shared.report_pairing_ends();
        was
    }

    /// Forgets the paired extension: its token stops working, and every
    /// open connection is closed. Returns whether an extension was paired.
    pub async fn unpair(&self) -> Result<bool, EngineError> {
        let was = self.shared.pairing().unpair()?;
        self.ask(|reply| Api::CloseAll {
            why: KILL_UNPAIRED,
            reply,
        })
        .await?;
        if was {
            self.shared.emit(EngineEvent::Unpaired);
        }
        Ok(was)
    }

    /// Gives the pairing a name the user chose (at most 40 characters), or
    /// takes it away with `None`. Returns whether there is a pairing.
    pub fn rename_pairing(&self, name: Option<&str>) -> Result<bool, EngineError> {
        self.shared.pairing().rename(name)
    }

    /// The granted folders.
    pub async fn scopes(&self) -> Result<Vec<Scope>, EngineError> {
        let n = self.node.clone();
        step(&self.dir, move || n.scopes()).await
    }

    async fn scopes_changed(&self) -> Result<(), EngineError> {
        let scopes = self.scopes().await?;
        let instructions = instructions_for(
            &scopes,
            self.shared.ai_home.as_deref(),
            &self.mcp.catalogue(),
            self.web.settings().enabled,
            &self.extra_tools(),
        );
        self.shared.workstyle.set_roots(&scopes);
        self.core_tx
            .send(CoreMsg::Api(Api::ScopesChanged {
                instructions,
                commands_on: commands_on(&scopes),
            }))
            .await
            .map_err(|_| EngineError::Stopped)
    }

    /// Grants a folder. The instruction block is sent again to every chat
    /// tab, since it lists the folders. A folder that would make the block
    /// longer than its limit (section 3, "Frame size") is not granted: the
    /// earlier grants stay as they were and the result is
    /// [`EngineError::Refused`].
    /// Where a command given by bare name would be found, as `proc.run`
    /// finds it (never in the working folder), for the app's "Find it".
    /// `None` when it is not found or `name` has a folder in it.
    pub async fn find_program(&self, name: &str) -> Result<Option<String>, EngineError> {
        let n = self.node.clone();
        let name = name.to_owned();
        step(&self.dir, move || n.find_program(&name)).await
    }

    pub async fn add_scope(&self, path: &str, access: Access) -> Result<Scope, EngineError> {
        // By the folder and not by its path: one that was moved keeps its
        // grant when the change is taken back.
        let earlier = self.listed_scope(path).await;
        let n = self.node.clone();
        let p = path.to_owned();
        let scope = step(&self.dir, move || n.add_scope(&p, access)).await?;
        self.keep_or_take_back(scope, earlier).await
    }

    /// Keeps the changed grant `now` when the instruction block is within its
    /// limit, and else puts it back as it was, commands and all. A change
    /// that only takes something away is always kept.
    async fn keep_or_take_back(
        &self,
        now: Scope,
        earlier: Option<Scope>,
    ) -> Result<Scope, EngineError> {
        let narrower = earlier.as_ref().is_some_and(|was| {
            (now.access == Access::Read || was.access == Access::ReadWrite)
                && (was.commands || !now.commands)
                && now.path.len() <= was.path.len()
        });
        if narrower || self.instructions_fit().await? {
            return self.scopes_changed().await.map(|()| now);
        }
        let n = self.node.clone();
        step(&self.dir, move || match earlier {
            None => n.remove_scope(&now.path).map(drop),
            Some(was) if was.access == Access::Read => {
                n.add_scope(&now.path, Access::Read).map(drop)
            }
            Some(was) => n.set_scope_write(&now.path, was.commands).map(drop),
        })
        .await?;
        Err(too_many_folders())
    }

    /// Whether the instruction block with the grants as they are now is within
    /// its limit.
    async fn instructions_fit(&self) -> Result<bool, EngineError> {
        let scopes = self.scopes().await?;
        let block = instructions_for(
            &scopes,
            self.shared.ai_home.as_deref(),
            &self.mcp.catalogue(),
            self.web.settings().enabled,
            &self.extra_tools(),
        );
        Ok(block.chars().count() <= MAX_INSTRUCTIONS_CHARS)
    }

    /// The grant the folder at `path` has of its own, however the path is
    /// spelled; changes nothing.
    pub async fn listed_scope(&self, path: &str) -> Option<Scope> {
        let n = self.node.clone();
        let p = path.to_owned();
        let found = blocking(&self.dir, move || n.listed_scope(&p)).await;
        found.ok().flatten()
    }

    /// Switches commands on or off for a granted read and write folder
    /// (section 6, "Commands"). The instruction block is sent again, since
    /// it lists the command tools only while commands are on somewhere.
    /// Turning commands off does not stop processes already running.
    pub async fn set_commands(&self, path: &str, on: bool) -> Result<Scope, EngineError> {
        let n = self.node.clone();
        let p = path.to_owned();
        let scope = step(&self.dir, move || n.set_commands(&p, on)).await?;
        self.scopes_changed().await.map(|()| scope)
    }

    /// Makes a granted folder read and write with commands on or off, in one
    /// step (section 6, "Commands"), and sends the instruction block again.
    /// As with [`Engine::add_scope`], a change that would make the block
    /// longer than its limit is taken back.
    pub async fn set_scope_write(&self, path: &str, commands: bool) -> Result<Scope, EngineError> {
        let n = self.node.clone();
        let p = path.to_owned();
        let (earlier, scope) = step(&self.dir, move || n.set_scope_write(&p, commands)).await?;
        self.keep_or_take_back(scope, Some(earlier)).await
    }

    /// The AI's processes: this run's, running first, then the commands
    /// earlier runs of Galamay left open, from the journal.
    pub async fn processes(&self) -> Result<Vec<ProcessInfo>, EngineError> {
        let p = self.procs.clone();
        blocking(&self.dir, move || p.list()).await
    }

    /// Up to `max` lines (at most 2,000) of a process's output from line
    /// `from` (1 is the first).
    pub async fn process_output(
        &self,
        id: &str,
        from: u64,
        max: u64,
    ) -> Result<OutputPage, EngineError> {
        let p = self.procs.clone();
        let id = id.to_owned();
        blocking(&self.dir, move || p.output(&id, from, max))
            .await?
            .map_err(EngineError::Refused)
    }

    /// Stops a process and everything it started.
    pub async fn stop_process(&self, id: &str) -> Result<(), EngineError> {
        let p = self.procs.clone();
        let id = id.to_owned();
        blocking(&self.dir, move || p.stop(&id))
            .await?
            .map_err(EngineError::Refused)
    }

    /// Restarts a process that runs, or ran, in the background: stops it if
    /// it runs and starts it again with the same program, arguments and
    /// folder, as the same process with the same output. The node checks the
    /// command as it checks any command; the click is the approval.
    pub async fn restart_process(&self, id: &str) -> Result<(), EngineError> {
        let p = self.procs.clone();
        let id = id.to_owned();
        blocking(&self.dir, move || p.restart_by_user(&id))
            .await?
            .map_err(EngineError::Refused)
    }

    /// Sends a message about a process into the chat that started it, as the
    /// user's own: `note` in the user's words, or, when it is empty, a
    /// request to look at the process. The message names the process and how
    /// it stands; its output is not in it, the AI reads that with
    /// `proc.read`, masked as always. Refused while the chat is busy, a task
    /// works in it, or its tab shows another chat.
    pub async fn tell_about_process(&self, id: &str, note: &str) -> Result<(), EngineError> {
        let note = note.trim();
        if note.chars().count() > MAX_PROCESS_NOTE_CHARS {
            return Err(EngineError::Refused(format!(
                "The message is longer than {MAX_PROCESS_NOTE_CHARS} characters, so nothing was sent."
            )));
        }
        if note
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(EngineError::Refused(
                "The message holds a character that cannot be typed, so nothing was sent.".into(),
            ));
        }
        let p = self
            .processes()
            .await?
            .into_iter()
            .find(|p| !p.earlier && p.id == id)
            .ok_or_else(|| {
                EngineError::Refused("That process is not in the list any more.".into())
            })?;
        let not_open = || {
            EngineError::Refused(
                "The chat that started it is not open, so nothing was sent.".into(),
            )
        };
        // Only a process of an earlier run has no tab; a tab that does not
        // exist is answered as one that is not open.
        let tab = p.tab.unwrap_or(TabId::MIN);
        let stands = if p.running {
            "it is still running".to_owned()
        } else if let Some(code) = p.exit_code {
            format!("it ended with exit code {code}")
        } else {
            "it has ended".to_owned()
        };
        let text = if note.is_empty() {
            format!(
                "Look at process {id} ({stands}): read its output with proc.read, tell me how it is going, and say what you would do if something is wrong."
            )
        } else {
            format!("About process {id} ({stands}): {note}")
        };
        self.ask(|reply| Api::Say {
            tab,
            text,
            chat: Some(p.chat),
            by_user: true,
            reply,
        })
        .await
        .and_then(std::convert::identity)
        .map(|_| ())
        .map_err(|e| match e {
            EngineError::UnknownTab(_) => not_open(),
            e => e,
        })
    }

    /// Gives a command waiting in the foreground `secs` more seconds.
    pub async fn more_time(&self, id: &str, secs: u64) -> Result<(), EngineError> {
        let p = self.procs.clone();
        let id = id.to_owned();
        blocking(&self.dir, move || p.more_time(&id, secs))
            .await?
            .map_err(EngineError::Refused)
    }

    /// Moves a command waiting in the foreground to the background now: the
    /// AI gets its result with the status `running`.
    pub async fn to_background(&self, id: &str) -> Result<(), EngineError> {
        let p = self.procs.clone();
        let id = id.to_owned();
        blocking(&self.dir, move || p.to_background(&id))
            .await?
            .map_err(EngineError::Refused)
    }

    /// Sets a running process's time limit, counted from its start, or
    /// removes it (`None`).
    pub async fn set_process_limit(&self, id: &str, secs: Option<u64>) -> Result<(), EngineError> {
        let p = self.procs.clone();
        let id = id.to_owned();
        blocking(&self.dir, move || p.set_limit(&id, secs))
            .await?
            .map_err(EngineError::Refused)
    }

    /// The connected servers as the user set them (section 6, "Connected
    /// servers"). Their headers and environment may hold tokens.
    pub fn mcp_config(&self) -> McpConfig {
        self.mcp.config()
    }

    /// Replaces the connected servers and saves them. Only the desktop app
    /// calls this; nothing from the link can. A change of a server's rule
    /// (Allow, Ask or Block) is written to the settings record first, and a
    /// change that loosens one is refused if it cannot be written.
    pub async fn set_mcp_config(&self, config: McpConfig) -> Result<(), EngineError> {
        config.check().map_err(EngineError::Refused)?;
        let (lines, loosens) = rule_changes(&self.mcp.config(), &config);
        if let Err(e) = crate::settings_log::append(&self.dir, crate::taskstore::now_ms(), &lines) {
            if loosens {
                return Err(EngineError::Io(e));
            }
        }
        for l in &lines {
            self.shared.note("settings", None, None, l);
        }
        let m = self.mcp.clone();
        let handle = tokio::runtime::Handle::current();
        blocking(&self.dir, move || {
            let _enter = handle.enter();
            m.set_config(config)
        })
        .await?
        .map_err(EngineError::Refused)
    }

    /// The web settings (section 6, "Web tools").
    pub fn web_settings(&self) -> crate::web::WebSettings {
        self.web.settings()
    }

    /// Changes the web settings and keeps them. This is the only way to
    /// change them: no message from the extension, no tool result and no
    /// control tool can. A host entry that is not a host name is refused
    /// and nothing changes. The change is written to the settings record
    /// first; a change that allows more is refused if that fails.
    pub async fn set_web_settings(
        &self,
        settings: crate::web::WebSettings,
    ) -> Result<crate::web::WebSettings, EngineError> {
        let new = settings.cleaned().map_err(EngineError::Refused)?;
        let (lines, loosens) = web_changes(&self.web.settings(), &new);
        if let Err(e) = crate::settings_log::append(&self.dir, crate::taskstore::now_ms(), &lines) {
            if loosens {
                return Err(EngineError::Io(e));
            }
        }
        for l in &lines {
            self.shared.note("settings", None, None, l);
        }
        new.save(&self.dir).map_err(EngineError::Io)?;
        let was_on = self.web.settings().enabled;
        self.web.set_settings(new.clone());
        let n = self.node.clone();
        let policy = new.policy();
        step(&self.dir, move || n.set_web_policy(policy)).await?;
        if was_on != new.enabled {
            // The instruction block lists the web tools only while they are on.
            self.scopes_changed().await?;
        }
        Ok(new)
    }

    /// How each connected server is doing, with its tools.
    pub fn mcp_servers(&self) -> Vec<ServerStatus> {
        self.mcp.statuses()
    }

    /// Finds out where a sign-in to a server goes, for the user to read
    /// before the browser opens. Only the desktop app calls this and the
    /// three below: nothing from the link, the AI, the control server or a
    /// tool server can start a sign-in.
    pub async fn prepare_sign_in(&self, name: &str) -> Result<SignInPlan, EngineError> {
        self.mcp
            .sign_in_plan(name)
            .await
            .map_err(EngineError::Refused)
    }

    /// Begins the prepared sign-in and returns the address the app opens in
    /// the browser. A client ID and secret are only for a service that does
    /// not register Galamay by itself. `accept_apart` is the user's yes to
    /// the plan's `apart` hosts; without it such a sign-in is refused.
    pub async fn start_sign_in(
        &self,
        name: &str,
        client_id: Option<String>,
        client_secret: Option<String>,
        accept_apart: bool,
    ) -> Result<String, EngineError> {
        self.mcp
            .sign_in_start(name, client_id, client_secret, accept_apart)
            .await
            .map_err(EngineError::Refused)
    }

    /// Stops waiting for the browser.
    pub fn cancel_sign_in(&self, name: &str) {
        self.mcp.sign_in_cancel(name);
    }

    /// Deletes a server's sign-in and asks the service to end it. The
    /// sentence returned says what could not be done there.
    pub async fn sign_out_server(&self, name: &str) -> Result<Option<String>, EngineError> {
        self.mcp.sign_out(name).await.map_err(EngineError::Refused)
    }

    /// Connects a server again.
    pub fn reconnect_mcp_server(&self, name: &str) -> Result<(), EngineError> {
        self.mcp.reconnect(name).map_err(EngineError::Refused)
    }

    /// The attachment settings (section 3, "Attachments").
    pub fn attachment_settings(&self) -> AttachmentSettings {
        *self
            .attach_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Changes the attachment settings; the extension is told at once.
    pub async fn set_attachment_settings(
        &self,
        settings: AttachmentSettings,
    ) -> Result<AttachmentSettings, EngineError> {
        settings.save(&self.dir).map_err(EngineError::Io)?;
        *self
            .attach_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = settings;
        self.core_tx
            .send(CoreMsg::Api(Api::SetAttachmentSettings { settings }))
            .await
            .map_err(|_| EngineError::Stopped)?;
        Ok(settings)
    }

    /// Tells the extension the language the app's window shows. It is not
    /// kept: the app says it after every start.
    pub async fn set_language(&self, language: Option<String>) -> Result<(), EngineError> {
        self.core_tx
            .send(CoreMsg::Api(Api::SetLanguage { language }))
            .await
            .map_err(|_| EngineError::Stopped)
    }

    /// The user's roles (section 7, "Roles"), in their order.
    pub fn roles(&self) -> Vec<crate::Role> {
        self.roles.list()
    }

    /// Replaces the roles. A chat that has one keeps it as it was given.
    pub async fn set_roles(&self, list: Vec<crate::Role>) -> Result<(), EngineError> {
        let p = self.roles.clone();
        blocking(&self.dir, move || p.set(list))
            .await?
            .map_err(|why| EngineError::Refused(format!("Nothing was saved: {why}.")))
    }

    /// Gives a chat the role named `role`, or with `None` takes its role
    /// away. The user's choice, made in the desktop app: no call of the AI
    /// and no message of the extension or the control server can. Calls
    /// waiting for approval that it does not allow are refused at once.
    pub async fn set_chat_role(
        &self,
        chat: &str,
        role: Option<&str>,
    ) -> Result<Option<String>, EngineError> {
        let role = match role {
            None => None,
            Some(name) => Some(
                self.roles
                    .list()
                    .into_iter()
                    .find(|r| r.name == name)
                    .ok_or_else(|| EngineError::Refused(format!("No role is named {name}.")))?,
            ),
        };
        let label = self.label_of_chat(chat).await?;
        let note = self
            .chats
            .set_role(chat, label, role.as_ref())
            .map_err(EngineError::Refused)?;
        self.access_changed(Some(chat.to_owned()))
            .await
            .map(|()| note)
    }

    /// The user's own commands (section 6, "Your own commands"), in their
    /// order.
    pub fn my_commands(&self) -> Vec<crate::SavedCommand> {
        self.my_commands.list()
    }

    /// Replaces the user's own commands. The open chats are told at once; a
    /// call always uses the list as it is then.
    pub async fn set_my_commands(&self, list: Vec<crate::SavedCommand>) -> Result<(), EngineError> {
        let p = self.my_commands.clone();
        blocking(&self.dir, move || p.set(list))
            .await?
            .map_err(|why| EngineError::Refused(format!("Nothing was saved: {why}.")))?;
        self.core_tx
            .send(CoreMsg::Api(Api::MyCommandsChanged))
            .await
            .map_err(|_| EngineError::Stopped)
    }

    /// The user's hooks, in their order: the order they run in.
    pub fn hooks(&self) -> Vec<crate::SavedHook> {
        self.hooks.list()
    }

    /// The file of hooks that could not be read, if any. While there is one,
    /// every call a hook may be for is refused; [`Engine::set_hooks`] with
    /// any list ends that.
    pub fn hooks_lost(&self) -> Option<String> {
        self.hooks.lost()
    }

    /// Replaces the user's hooks. This is the only way to make, change,
    /// switch on, order or remove one: no message from the extension, no
    /// tool, no control tool and no tool server can. A hook that is new,
    /// changed or switched on must name real tools and a program that
    /// exists, given by its full path, that the AI cannot write to; its
    /// folder must be a granted one. Each change is written to the settings
    /// record first, and a change that lets more run is refused if that
    /// fails.
    pub async fn set_hooks(&self, list: Vec<crate::SavedHook>) -> Result<(), EngineError> {
        let n = self.node.clone();
        let scopes = step(&self.dir, move || n.scopes()).await?;
        let refuse = |why: String| EngineError::Refused(format!("Nothing was saved: {why}."));
        let old = self.hooks.list();
        if let Some(why) = crate::hooks::save_problem(&old, &list, &scopes) {
            return Err(refuse(why));
        }
        let (mut lines, mut loosens) = crate::hooks::changes(&old, &list);
        // Going on without a lost list lets calls run again.
        if self.hooks.lost().is_some() {
            lines.insert(
                0,
                "The hooks were saved anew; the list that could not be read no longer stops calls."
                    .into(),
            );
            loosens = true;
        }
        if let Err(e) = crate::settings_log::append(&self.dir, crate::taskstore::now_ms(), &lines) {
            if loosens {
                return Err(EngineError::Io(e));
            }
        }
        let store = self.hooks.clone();
        blocking(&self.dir, move || store.set(list))
            .await?
            .map_err(refuse)?;
        for l in &lines {
            self.shared.note("settings", None, None, l);
        }
        Ok(())
    }

    /// The user's saved prompts (section 6, "Prompt library"), in their
    /// order.
    pub fn prompts(&self) -> Vec<crate::SavedPrompt> {
        self.prompts.list()
    }

    /// Replaces the saved prompts; the extension is told at once.
    pub async fn set_prompts(&self, list: Vec<crate::SavedPrompt>) -> Result<(), EngineError> {
        let p = self.prompts.clone();
        blocking(&self.dir, move || p.set(list))
            .await?
            .map_err(|why| EngineError::Refused(format!("Nothing was saved: {why}.")))?;
        self.core_tx
            .send(CoreMsg::Api(Api::PromptsChanged))
            .await
            .map_err(|_| EngineError::Stopped)
    }

    /// Asks a tab's page what the extension finds on it (section 3,
    /// `probe`), and waits up to [`crate::PROBE_TIMEOUT`] for the answer.
    /// An unknown tab is [`EngineError::UnknownTab`]; no answer in time, or
    /// a session that ends first, is [`EngineError::NoAnswer`]. The report
    /// is kept for [`Engine::last_probe`] and announced as
    /// [`EngineEvent::ProbeReport`].
    pub async fn probe_chat(&self, tab: TabId) -> Result<ProbeReport, EngineError> {
        Ok(self.probe_chat_traced(tab, false).await?.report)
    }

    /// Like [`Engine::probe_chat`], and with `trace` true also asks the page
    /// adapter for its recent steps (the `trace` of `probe` and
    /// `probe_result`: counts, states and short ids, never page text). The
    /// trace is returned to this caller only: the kept report and the
    /// [`EngineEvent::ProbeReport`] never hold it.
    pub async fn probe_chat_traced(
        &self,
        tab: TabId,
        trace: bool,
    ) -> Result<ProbeAnswer, EngineError> {
        self.ask(|reply| Api::ProbeChat { tab, trace, reply })
            .await?
    }

    /// The newest probe report of a tab, if the tab was probed.
    pub fn last_probe(&self, tab: TabId) -> Option<ProbeReport> {
        self.shared.last_probe(tab)
    }

    /// The safety settings (section 5, "Masked values").
    pub fn safety_settings(&self) -> SafetySettings {
        *self
            .safety_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Changes the safety settings and keeps them. This is the only way to
    /// change them: no message from the extension can.
    pub async fn set_safety_settings(
        &self,
        settings: SafetySettings,
    ) -> Result<SafetySettings, EngineError> {
        settings.save(&self.dir).map_err(EngineError::Io)?;
        *self
            .safety_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = settings;
        self.core_tx
            .send(CoreMsg::Api(Api::SetSafetySettings { settings }))
            .await
            .map_err(|_| EngineError::Stopped)?;
        Ok(settings)
    }

    /// The settings for instruction files and skills (section 6).
    pub fn workstyle_settings(&self) -> crate::workstyle::WorkStyleSettings {
        self.shared.workstyle.settings()
    }

    /// Changes the settings for instruction files and skills and keeps them;
    /// returns those in force. Only the desktop app calls this: no message
    /// from the extension and no tool can. A chat already started keeps
    /// what it was given; the change is for the chats that start after it.
    pub async fn set_workstyle_settings(
        &self,
        settings: crate::workstyle::WorkStyleSettings,
    ) -> Result<crate::workstyle::WorkStyleSettings, EngineError> {
        let ws = self.shared.workstyle.clone();
        let node = self.node.clone();
        blocking(&self.dir, move || {
            let set = ws.set_settings(settings)?;
            ws.refresh_node(&node);
            Ok(set)
        })
        .await?
        .map_err(EngineError::Io)
    }

    /// Every skill folder found, with whether it can be used and why not.
    pub async fn skills(&self) -> Result<Vec<crate::skills::SkillInfo>, EngineError> {
        let ws = self.shared.workstyle.clone();
        let node = self.node.clone();
        blocking(&self.dir, move || {
            ws.refresh_node(&node);
            ws.skills()
        })
        .await
    }

    /// The folder of the user's own skills, made if it is not there.
    pub async fn skills_folder(&self) -> Result<std::path::PathBuf, EngineError> {
        let ws = self.shared.workstyle.clone();
        blocking(&self.dir, move || ws.ensure_skills_dir())
            .await?
            .map_err(EngineError::Io)
    }

    /// The folder of one skill, for "Open folder": `folder` is the
    /// `folder` of an entry [`Engine::skills`] lists, and no other folder is
    /// given out.
    pub async fn skill_folder(&self, folder: &str) -> Result<std::path::PathBuf, EngineError> {
        let ws = self.shared.workstyle.clone();
        let folder = folder.to_owned();
        blocking(&self.dir, move || ws.skill_folder(&folder))
            .await?
            .map_err(EngineError::Refused)
    }

    /// The user-wide instructions as written (empty when there are none).
    pub async fn user_instructions(&self) -> Result<String, EngineError> {
        let ws = self.shared.workstyle.clone();
        blocking(&self.dir, move || ws.user_instructions()).await
    }

    /// Replaces the user-wide instructions: at most
    /// [`crate::USER_FILE_MAX_CHARS`] characters; empty text removes the
    /// file. The next chat to start is given the new text.
    pub async fn set_user_instructions(&self, text: &str) -> Result<(), EngineError> {
        let ws = self.shared.workstyle.clone();
        let text = text.to_owned();
        blocking(&self.dir, move || ws.set_user_instructions(&text))
            .await?
            .map_err(EngineError::Refused)
    }

    /// The user-wide instruction file, made empty if it is not there, for
    /// "Open file".
    pub async fn user_instructions_file(&self) -> Result<std::path::PathBuf, EngineError> {
        let ws = self.shared.workstyle.clone();
        blocking(&self.dir, move || ws.ensure_user_file())
            .await?
            .map_err(EngineError::Io)
    }

    /// What each chat was given at its start: the instruction files and
    /// how many skills, the newest chat first.
    pub fn instruction_uses(&self) -> Vec<crate::workstyle::ChatInstructions> {
        self.shared.workstyle.uses()
    }

    /// The size of a result for each site (section 5, "Result size per
    /// site"): every known site, then any other the user set.
    pub fn site_sizes(&self) -> Vec<SiteSize> {
        self.site_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .list()
    }

    /// Sets the size of a result for one site, 4,000 to 8,000 characters,
    /// or puts it back to the site's default with `None`, and keeps it.
    /// This is the only way to change it: no message from the extension and
    /// no tool of the control server can. It applies to results made from
    /// now on.
    pub async fn set_site_result_chars(
        &self,
        site: &str,
        chars: Option<usize>,
    ) -> Result<Vec<SiteSize>, EngineError> {
        let next = {
            let mut g = self
                .site_settings
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next = g.clone();
            next.set(site, chars).map_err(EngineError::Refused)?;
            next.save(&self.dir).map_err(EngineError::Io)?;
            *g = next.clone();
            next
        };
        self.core_tx
            .send(CoreMsg::Api(Api::SetSiteSettings {
                settings: next.clone(),
            }))
            .await
            .map_err(|_| EngineError::Stopped)?;
        Ok(next.list())
    }

    /// The access level of a chat that has none of its own (section 7,
    /// "Access level per chat"). New chats start at full access.
    pub fn default_access(&self) -> AccessLevel {
        self.chats.default_level()
    }

    /// Sets the level of chats that have none of their own. The user's
    /// choice, made in the desktop app: no call of the AI, tool result,
    /// message of the extension or tool of the control server can. Returns a
    /// note when the choice could not be kept past this run.
    pub async fn set_default_access(
        &self,
        level: AccessLevel,
    ) -> Result<Option<String>, EngineError> {
        let note = self
            .chats
            .set_default(level)
            .map_err(EngineError::Refused)?;
        self.access_changed(None).await.map(|()| note)
    }

    /// Every chat with a tab or with a level or plan switch of its own, with
    /// what may run in it.
    pub async fn chat_access(&self) -> Result<Vec<ChatAccess>, EngineError> {
        let open = self.ask(|reply| Api::OpenChats { reply }).await?;
        Ok(self.chats.list(&open))
    }

    /// Sets the access level of one chat: read only, read and write, or
    /// full. The user's choice, made in the desktop app. Calls waiting for
    /// approval that the new level does not allow are refused at once; the
    /// AI is told why in the results.
    pub async fn set_chat_access(
        &self,
        chat: &str,
        level: AccessLevel,
    ) -> Result<Option<String>, EngineError> {
        let label = self.label_of_chat(chat).await?;
        let note = self
            .chats
            .set_level(chat, label, level)
            .map_err(EngineError::Refused)?;
        self.access_changed(Some(chat.to_owned()))
            .await
            .map(|()| note)
    }

    /// Switches a group of tools on or off in one chat. The user's switch,
    /// made in the desktop app. Calls waiting for approval that it covers are
    /// refused at once, as when the level is lowered.
    pub async fn set_chat_tools(
        &self,
        chat: &str,
        group: galamay_protocol::access::ToolGroup,
        on: bool,
    ) -> Result<Option<String>, EngineError> {
        let label = self.label_of_chat(chat).await?;
        let note = self
            .chats
            .set_group(chat, label, group, on)
            .map_err(EngineError::Refused)?;
        self.access_changed(Some(chat.to_owned()))
            .await
            .map(|()| note)
    }

    /// Turns plan mode on or off in one chat. The user's switch, made in
    /// the desktop app; the AI can only ask to turn it on (`plan.enter`).
    /// While it is on, only tools that read run, and the AI is asked for a
    /// plan first.
    pub async fn set_plan_mode(&self, chat: &str, on: bool) -> Result<Option<String>, EngineError> {
        let label = self.label_of_chat(chat).await?;
        let note = self
            .chats
            .set_plan(chat, label, on)
            .map_err(EngineError::Refused)?;
        self.access_changed(Some(chat.to_owned()))
            .await
            .map(|()| note)
    }

    /// The plans the AI sent that the user has not answered.
    pub fn pending_plans(&self) -> Vec<PendingPlan> {
        self.chats.pending_plans()
    }

    /// Answers the plan `seq` of `chat`. Approve ends plan mode (the chat is
    /// back at its level); reject keeps it on and sends `note`, at most
    /// [`crate::PLAN_NOTE_MAX`] characters, back to the AI.
    pub async fn answer_plan(
        &self,
        chat: &str,
        seq: u64,
        approve: bool,
        note: Option<&str>,
    ) -> Result<Option<String>, EngineError> {
        let kept = self
            .chats
            .answer_plan(chat, seq, approve, note)
            .map_err(EngineError::Refused)?;
        self.access_changed(Some(chat.to_owned()))
            .await
            .map(|()| kept)
    }

    async fn label_of_chat(
        &self,
        chat: &str,
    ) -> Result<Option<galamay_protocol::wire::ChatLabel>, EngineError> {
        let open = self.ask(|reply| Api::OpenChats { reply }).await?;
        Ok(open.into_iter().find(|l| l.chat == chat))
    }

    async fn access_changed(&self, chat: Option<String>) -> Result<(), EngineError> {
        self.core_tx
            .send(CoreMsg::Api(Api::AccessChanged { chat }))
            .await
            .map_err(|_| EngineError::Stopped)
    }

    /// The "Extra tools" switches (section 6, "Extra tools"): all off until
    /// the user turns them on.
    pub fn extra_tools(&self) -> galamay_protocol::extras::ExtraTools {
        self.node.extra_tools().unwrap_or_default()
    }

    /// Changes the "Extra tools" switches and keeps them. The node starts
    /// answering the tools that are on and blocking the others, and the
    /// instruction block, which lists only the tools that are on, is sent
    /// again to every chat tab. This is the only way to change them: no
    /// message from the extension and no control tool can.
    pub async fn set_extra_tools(
        &self,
        settings: galamay_protocol::extras::ExtraTools,
    ) -> Result<galamay_protocol::extras::ExtraTools, EngineError> {
        let was = self.extra_tools();
        crate::extras::save(&self.dir, &settings).map_err(EngineError::Io)?;
        let n = self.node.clone();
        step(&self.dir, move || n.set_extra_tools(settings)).await?;
        if was != settings {
            self.scopes_changed().await?;
            return self
                .core_tx
                .send(CoreMsg::Api(Api::ExtraToolsChanged { settings }))
                .await
                .map_or(Err(EngineError::Stopped), |()| Ok(settings));
        }
        Ok(settings)
    }

    /// The windows the user can choose for a `screen.capture` of a window.
    pub async fn capture_windows(&self) -> Result<Vec<crate::extras::WindowChoice>, EngineError> {
        self.ask(|reply| Api::ListWindows { reply }).await?
    }

    /// The user's choice of `window` for the waiting `screen.capture` call
    /// `call_id` of `task`: its picture is taken now, and the approval is
    /// offered again with a small copy of exactly that picture.
    pub async fn choose_window(
        &self,
        task: &str,
        call_id: &str,
        window: u32,
    ) -> Result<(), EngineError> {
        let (task, call_id) = (task.to_owned(), call_id.to_owned());
        self.ask(|reply| Api::ChooseWindow {
            task,
            call_id,
            window,
            reply,
        })
        .await?
    }

    /// The control server's settings: both off until the user turns them on.
    pub fn control_settings(&self) -> ControlSettings {
        *self
            .control_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Changes the control server's settings and keeps them. Turning
    /// `enabled` on starts the server, on a new port and with a new token;
    /// turning it off stops it and drops the token. This is the only way to
    /// change them: no message from the extension and no control tool can.
    /// A server that cannot start leaves the settings as they were
    /// ([`EngineError::Io`]).
    pub async fn set_control_settings(
        &self,
        settings: ControlSettings,
    ) -> Result<ControlSettings, EngineError> {
        let was = self.control_settings();
        if settings.enabled && !was.enabled {
            self.control.apply(true).await?;
        }
        if let Err(e) = settings.save(&self.dir) {
            if settings.enabled && !was.enabled {
                let _ = self.control.apply(false).await;
            }
            return Err(EngineError::Io(e));
        }
        *self
            .control_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = settings;
        if !settings.enabled && was.enabled {
            return self.control.apply(false).await.map(|()| settings);
        }
        Ok(settings)
    }

    /// The tool server: whether the user turned it on and where it is.
    pub fn tool_server(&self) -> ToolServerStatus {
        self.tools.status()
    }

    /// Turns the tool server on or off. This is the only way to: no message
    /// from the extension, no control tool and no connected program can.
    /// Turning it off disconnects every program. One that is on and cannot
    /// start stays on, with the reason in [`ToolServerStatus::problem`].
    pub async fn set_tool_server(&self, on: bool) -> Result<ToolServerStatus, EngineError> {
        self.tools.set_enabled(on).await
    }

    /// Picks another port for a tool server whose kept port is taken.
    pub async fn new_tool_server_port(&self) -> Result<ToolServerStatus, EngineError> {
        self.tools.new_port().await
    }

    /// The tool server's token, for the user's Show and Copy. It is made at
    /// the first use and kept.
    pub async fn tool_server_token(&self) -> Result<String, EngineError> {
        self.tools.token().await
    }

    /// Replaces the tool server's token; every connected program is cut off.
    pub async fn new_tool_server_token(&self) -> Result<(), EngineError> {
        self.tools.new_token().await
    }

    /// The programs connected to the tool server.
    pub async fn connected_programs(&self) -> Result<Vec<ProgramInfo>, EngineError> {
        self.ask(|reply| Api::Program(ProgramRequest::List { reply }))
            .await
    }

    /// Disconnects one of them, named by its [`ProgramInfo::id`]: its task
    /// is stopped. `false` when it was gone already.
    pub async fn disconnect_program(&self, id: &str) -> Result<bool, EngineError> {
        let id = id.to_owned();
        self.ask(|reply| Api::Program(ProgramRequest::Disconnect { id, reply }))
            .await
    }

    /// Where the control server is and its token; `None` while it is off.
    pub fn control_endpoint(&self) -> Option<ControlEndpoint> {
        self.control.endpoint()
    }

    /// The process settings.
    pub fn process_settings(&self) -> ProcessSettings {
        self.procs.settings()
    }

    /// Changes the process settings and keeps them. `on_quit` applies to
    /// processes started after the change.
    pub async fn set_process_settings(
        &self,
        settings: ProcessSettings,
    ) -> Result<ProcessSettings, EngineError> {
        let p = self.procs.clone();
        blocking(&self.dir, move || p.set_settings(settings))
            .await?
            .map_err(EngineError::Refused)
    }

    /// "Clear now": deletes the logs of every process that is not running.
    /// Returns how many files were deleted.
    pub async fn clear_process_logs(&self) -> Result<usize, EngineError> {
        let p = self.procs.clone();
        blocking(&self.dir, move || p.clear_logs()).await
    }

    /// Removes a granted folder. Returns whether it was granted. See
    /// [`Engine::remove_scope_report`] for what is true afterwards.
    pub async fn remove_scope(&self, path: &str) -> Result<bool, EngineError> {
        Ok(!self.remove_scope_report(path).await?.changes.is_empty())
    }

    /// What removing the grant named by `path` would change, for the user
    /// to confirm first (section 7 item 2): for each grant concerned,
    /// whether it would be removed or only listed where its folder is now,
    /// and what Galamay could still do in that folder through another grant
    /// (`after`: none, read through, read and write through, or unknown and
    /// why). `message` says it in plain words, including the warning that
    /// removing a read-only grant inside a read and write one makes the
    /// folder writable. Changes nothing; things can change before the user
    /// confirms, so [`Engine::remove_scope_report`] says what really
    /// happened.
    pub async fn scope_removal(&self, path: &str) -> Result<ScopeRemoval, EngineError> {
        let n = self.node.clone();
        let p = path.to_owned();
        step(&self.dir, move || n.scope_removal(&p)).await
    }

    /// Removes the grant named by `path`, like [`Engine::remove_scope`], and
    /// reports what is true now, read from the grants as the removal left
    /// them. The instruction block is sent again when anything changed.
    pub async fn remove_scope_report(&self, path: &str) -> Result<ScopeRemoval, EngineError> {
        let n = self.node.clone();
        let p = path.to_owned();
        let report = step(&self.dir, move || n.remove_scope_report(&p)).await?;
        if !report.changes.is_empty() {
            self.scopes_changed().await?;
        }
        Ok(report)
    }

    /// Every task the engine's task record or the node's journal knows,
    /// newest first, including tasks from before a restart, with each
    /// task's goal and latest state (section 9, "Engine restart").
    pub async fn tasks(&self) -> Result<Vec<TaskSummary>, EngineError> {
        let n = self.node.clone();
        let journal = step(&self.dir, move || n.tasks()).await?;
        let records = self.shared.task_store().all();
        let mut all = summaries(records, journal);
        let mut lists = self.todos.counts();
        for t in &mut all {
            t.todo = lists.remove(&t.id);
        }
        Ok(all)
    }

    /// The AI's task list as `task` last wrote it, for the details of a task
    /// that may be long over; `None` when it wrote none, or so long ago that
    /// the list is not kept any more.
    pub fn task_todo(&self, task: &str) -> Option<crate::todo::TodoList> {
        self.todos.of_task(task)
    }

    /// The chat tabs the extension reported and has not closed, by tab
    /// number: site, title, state, whether the tab is in the background and
    /// the site's mode. No message text. Changes come as
    /// [`EngineEvent::ChatsChanged`](crate::EngineEvent).
    pub async fn chats(&self) -> Result<Vec<ChatView>, EngineError> {
        let list = self.ask(|reply| Api::Chats { reply }).await?;
        Ok(list.into_iter().map(ChatView::from).collect())
    }

    /// The sites the extension listed on its session (section 3, `sites`);
    /// empty while it is not connected. The app opens a new chat only at an
    /// address from this list.
    pub fn sites(&self) -> Vec<SiteEntry> {
        self.shared.sites()
    }

    /// Tasks that are not ended.
    pub async fn live_tasks(&self) -> Result<Vec<LiveTask>, EngineError> {
        self.ask(|reply| Api::LiveTasks { reply }).await
    }

    /// The current cards of a task the engine holds (open, or among the
    /// most recently ended), oldest first: what the side panel shows, with
    /// `started_at`, `ends_at` and `progress` of a running call, for a
    /// window that opens or resyncs while calls run. Changes after this
    /// come as [`EngineEvent::Cards`](crate::EngineEvent).
    pub async fn task_cards(&self, task: &str) -> Result<Vec<Card>, EngineError> {
        let task = task.to_owned();
        self.ask(|reply| Api::TaskCards { task, reply }).await?
    }

    /// One task's journal entries, in step order.
    pub async fn journal(&self, task: &str) -> Result<Vec<JournalEntry>, EngineError> {
        let n = self.node.clone();
        let t = task.to_owned();
        step(&self.dir, move || n.journal(&t)).await
    }

    /// Undoes a task, or one step of it. An open task is stopped first
    /// (section 9, "Undo"). The extension's cards are updated.
    pub async fn undo(&self, task: &str, step: Option<u32>) -> Result<UndoReport, EngineError> {
        let task = task.to_owned();
        self.ask(|reply| Api::Undo { task, step, reply }).await?
    }

    /// Calls waiting for the user's approval, per task.
    pub async fn pending_approvals(&self) -> Result<Vec<PendingApproval>, EngineError> {
        self.ask(|reply| Api::Approvals { reply }).await
    }

    /// Approves or denies calls, exactly like a `decision` from the
    /// extension. Each call is named with the `preview` token of the
    /// [`CallPreview`](crate::CallPreview) the user was shown. Every call
    /// must be waiting for a decision in that task with exactly that token;
    /// otherwise nothing is decided, and a differing token gives
    /// [`EngineError::PreviewMismatch`]. A call decided already, here or in
    /// the extension, gives [`EngineError::Refused`].
    ///
    /// When calls of the approval are left undecided, the extension is sent
    /// a new `approval` with only those calls and their unchanged previews,
    /// and [`EngineEvent::ApprovalPending`](crate::EngineEvent) is emitted
    /// with the same calls; a decision from the extension does the same.
    pub async fn decide(
        &self,
        task: &str,
        calls: Vec<DecidedCall>,
        allow: bool,
        remember: Remember,
    ) -> Result<(), EngineError> {
        let task = task.to_owned();
        self.ask(|reply| Api::Decide {
            task,
            calls,
            allow,
            remember,
            reply,
        })
        .await?
    }

    /// The rules of the Auto allow-list (section 6, "Auto allow-list").
    pub fn command_rules(&self) -> Vec<CommandRule> {
        self.rules.list()
    }

    /// Adds a rule to the Auto allow-list, for the user's own entry in the
    /// desktop app. The rule is checked: a shell, an interpreter or a
    /// program that runs project code has only exact arguments, a path must
    /// be a full path to a program, and a rule already there is returned as
    /// it is. Nothing from the link or the control server can call this.
    pub fn add_command_rule(&self, draft: RuleDraft) -> Result<CommandRule, EngineError> {
        self.rules
            .add(&draft, now_secs())
            .map_err(EngineError::Refused)
    }

    /// Removes a rule. A command that waits for approval because Auto mode
    /// let it through under this rule is asked again. Returns whether there
    /// was such a rule.
    pub async fn remove_command_rule(&self, id: &str) -> Result<bool, EngineError> {
        let removed = self.rules.remove(id).map_err(EngineError::Refused)?;
        if removed {
            self.core_tx
                .send(CoreMsg::Api(Api::RulesChanged))
                .await
                .map_err(|_| EngineError::Stopped)?;
        }
        Ok(removed)
    }

    /// Makes a rule from a command that waits for the user's answer, for
    /// the user's own click on "Always allow this program with these
    /// arguments" (`any_args` false) or "... with any arguments" (true).
    /// The command is named like a decision, with the `preview` token the
    /// user was shown. The rule is made from what the plan found (the
    /// resolved program and the arguments), never from text the AI wrote,
    /// and never for a dangerous command, a program the AI could replace or
    /// a program that runs code. The command itself is still decided apart,
    /// with [`Engine::decide`].
    pub async fn allow_command_always(
        &self,
        task: &str,
        call: DecidedCall,
        any_args: bool,
    ) -> Result<CommandRule, EngineError> {
        let task = task.to_owned();
        self.ask(|reply| Api::AllowAlways {
            task,
            call,
            any_args,
            reply,
        })
        .await?
    }

    /// The approval mode in force (section 7, "Approval modes").
    pub async fn mode(&self) -> Result<ApprovalMode, EngineError> {
        self.ask(|reply| Api::Mode { reply }).await
    }

    /// Sets the approval mode; the desktop app may set any mode. Returns
    /// the mode now in force. The extension is sent `mode` and
    /// [`EngineEvent::ModeChanged`] is emitted when it changes.
    ///
    /// A higher mode applies at once to calls waiting for approval: each one
    /// it allows is decided as allowed, as if the user had allowed it, and
    /// runs with every check of an approved call. A lower mode revokes
    /// nothing already allowed. Every mode is kept across a restart. A higher
    /// mode that cannot be saved is not set ([`EngineError::Refused`]); a
    /// lower one is set anyway, with a warning.
    pub async fn set_mode(&self, mode: ApprovalMode) -> Result<ApprovalMode, EngineError> {
        self.ask(|reply| Api::SetMode { mode, reply }).await?
    }

    /// How many calls waiting for approval right now would run without
    /// asking if the mode were raised to `mode`: exactly the calls
    /// [`Engine::set_mode`] would decide, counted with the same rule. For a
    /// confirmation such as "3 waiting calls will run without asking".
    /// Changes nothing. The count can be out of date by the time the user
    /// confirms (a call may be decided, or a new approval may open); the
    /// raise itself decides from the state it finds, so nothing depends on
    /// this number. 0 for `mode` at or below the mode in force.
    pub async fn would_run_without_asking(&self, mode: ApprovalMode) -> Result<usize, EngineError> {
        self.ask(|reply| Api::WouldRun { mode, reply }).await
    }

    /// Stops a task, like the extension's stop button.
    pub async fn stop_task(&self, task: &str) -> Result<(), EngineError> {
        let task = task.to_owned();
        self.ask(|reply| Api::StopTask { task, reply }).await?
    }

    /// Continue on a paused task (section 3, `resume`): it goes on, and
    /// results that could not be typed are typed again.
    pub async fn resume_task(&self, task: &str) -> Result<(), EngineError> {
        let task = task.to_owned();
        self.ask(|reply| Api::Resume { task, reply }).await?
    }

    /// Stops one running call of a task (a long server-tool call, or a
    /// command in the foreground); the task goes on, and the AI reads in
    /// the call's result that the user stopped it.
    pub async fn stop_call(&self, task: &str, call_id: &str) -> Result<(), EngineError> {
        let (task, call_id) = (task.to_owned(), call_id.to_owned());
        self.ask(|reply| Api::StopCall {
            task,
            call_id,
            reply,
        })
        .await?
    }

    /// Stops the engine: closes the listener and every connection, lets a
    /// running call finish, starts no further call, and releases the node's
    /// data folder before returning.
    pub async fn stop(self) {
        self.tools.stop().await;
        drop(self.tools);
        self.control.stop().await;
        // It holds the node and the process table.
        drop(self.control);
        self.servers.abort();
        self.mcp.shutdown();
        let _ = self.shutdown.send(true);
        // A plan that waits for the user ends with the engine.
        self.chats.close();
        let _ = self.accept.await;
        let _ = self.reaper.await;
        let (done, wait) = oneshot::channel();
        if self.core_tx.send(CoreMsg::Shutdown { done }).await.is_ok() {
            let _ = wait.await;
        }
        let _ = self.core.await;
        // The process table holds the node too.
        drop(self.procs);
        // Node calls of the API that were abandoned midway may still hold
        // the node for a moment; wait for them so the data folder is free.
        let node = self.node;
        for _ in 0..500 {
            if Arc::strong_count(&node) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(node);
    }
}

/// What changed between two sets of servers in what the AI may do: each
/// server's rule, as a sentence for the settings record, and whether any
/// change lets more run without asking (a server set to Allow, or a Block
/// lifted).
fn rule_changes(old: &McpConfig, new: &McpConfig) -> (Vec<String>, bool) {
    use crate::mcp::config::ServerRule;
    let mut lines = Vec::new();
    let mut loosens = false;
    for s in &new.servers {
        let was = old.servers.iter().find(|o| o.name == s.name);
        let before = was.map_or(ServerRule::Ask, |o| o.rule);
        if was.is_none() && s.rule == ServerRule::Ask {
            continue;
        }
        if before != s.rule {
            lines.push(format!(
                "The rule of tool server {} was set to {} (it was {}).",
                s.name,
                s.rule.as_str(),
                before.as_str()
            ));
            loosens |= s.rule == ServerRule::Allow || before == ServerRule::Block;
        }
    }
    (lines, loosens)
}

/// What changed between two web settings, as sentences for the settings
/// record, and whether any change allows more.
fn web_changes(
    old: &crate::web::WebSettings,
    new: &crate::web::WebSettings,
) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut loosens = false;
    if old.enabled != new.enabled {
        lines.push(format!(
            "The web tools were switched {}.",
            if new.enabled { "on" } else { "off" }
        ));
        loosens |= new.enabled;
    }
    if old.allow_local != new.allow_local {
        lines.push(format!(
            "Local addresses for the web tools were {}.",
            if new.allow_local {
                "allowed"
            } else {
                "no longer allowed"
            }
        ));
        loosens |= new.allow_local;
    }
    if old.search_source != new.search_source {
        lines.push(format!(
            "The source of web searches was set to {}.",
            match new.search_source {
                crate::web::SearchChoice::Duckduckgo => "the public results page",
                crate::web::SearchChoice::Searxng => "a SearXNG instance",
            }
        ));
    }
    if old.searxng_url != new.searxng_url {
        lines.push(if new.searxng_url.is_empty() {
            "The SearXNG address for web searches was cleared.".to_owned()
        } else {
            format!(
                "The SearXNG address for web searches was set to {}.",
                new.searxng_url
            )
        });
    }
    for (what, before, after) in [
        ("reading", &old.read_hosts, &new.read_hosts),
        ("changing", &old.write_hosts, &new.write_hosts),
    ] {
        for h in after.iter().filter(|h| !before.contains(h)) {
            lines.push(format!(
                "The host {h} was allowed for {what} without asking in Auto mode."
            ));
            loosens = true;
        }
        for h in before.iter().filter(|h| !after.contains(h)) {
            lines.push(format!(
                "The host {h} is no longer allowed for {what} without asking."
            ));
        }
    }
    (lines, loosens)
}

#[cfg(test)]
mod rest_tests;

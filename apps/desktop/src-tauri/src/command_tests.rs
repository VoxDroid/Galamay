//! The commands as the window calls them: over Tauri's message channel, by
//! name and with the argument names `src/lib/backend.ts` sends, on a mock
//! runtime (no window is made) and a real engine over a temporary data
//! folder.
//!
//! Left out on purpose: the commands that open a browser, a folder or a file
//! and that write the sign-in entry. Those that are listed here are only
//! called where they stop before doing so.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::Manager as _;
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tempfile::TempDir;

use crate::autostart::Autostart;
use crate::commands::{self, Hub};
use crate::core::{AppCore, CoreOptions};
use crate::model::{EngineView, UiEvent};
use crate::notify::Notified;
use crate::shell::{self, StartHidden};
use crate::store::CloseWindow;
use crate::updates::Updates;

struct Window {
    view: tauri::WebviewWindow<MockRuntime>,
    core: Arc<AppCore>,
    _data: TempDir,
    _app: tauri::App<MockRuntime>,
}

impl Window {
    /// The window over an engine that has not started.
    fn without_engine() -> Window {
        let data = tempfile::tempdir().unwrap();
        Window::at(data)
    }

    fn at(data: TempDir) -> Window {
        let folder = data.path().to_owned();
        Window::over(data, &folder)
    }

    fn over(data: TempDir, folder: &std::path::Path) -> Window {
        let core = AppCore::new(
            folder,
            CoreOptions {
                port: Some(0),
                elevated: Some(false),
                ..CoreOptions::default()
            },
        );
        let app = mock_builder()
            .manage(core.clone())
            .manage(Hub::default())
            .manage(Updates::new(false))
            .manage(Notified::default())
            .manage(StartHidden::default())
            // A name no sign-in entry has; it is only ever asked about.
            .manage(Autostart::new("Galamay (no entry has this name)", &[]))
            .invoke_handler(tauri::generate_handler![
                commands::snapshot,
                commands::status,
                commands::scopes,
                commands::approvals,
                commands::history,
                commands::journal,
                commands::start_pairing,
                commands::cancel_pairing,
                commands::unlock_pairing,
                commands::unpair,
                commands::add_folder,
                commands::set_folder_access,
                commands::remove_folder,
                commands::folder_removal,
                commands::decide,
                commands::undo,
                commands::stop_task,
                commands::retry_start,
                commands::set_close_window,
                commands::set_start_in_tray,
                commands::set_look,
                commands::language,
                commands::set_language,
                commands::update_state,
                commands::set_look_for_updates,
                commands::set_mode,
                commands::mode_would_run,
                commands::dismiss_bypass_ended,
                commands::set_notify_when_hidden,
                commands::set_commands,
                commands::processes,
                commands::process_output,
                commands::stop_process,
                commands::restart_process,
                commands::tell_about_process,
                commands::more_time,
                commands::to_background,
                commands::set_process_limit,
                commands::set_process_settings,
                commands::clear_process_logs,
                commands::open_process_log,
                commands::mcp_config,
                commands::set_mcp_config,
                commands::mcp_servers,
                commands::reconnect_mcp_server,
                commands::prepare_sign_in,
                commands::start_sign_in,
                commands::cancel_sign_in,
                commands::sign_out_server,
                commands::set_attachment_settings,
                commands::web_settings,
                commands::set_web_settings,
                commands::set_safety_settings,
                commands::command_rules,
                commands::add_command_rule,
                commands::remove_command_rule,
                commands::allow_command_always,
                commands::set_extra_tools,
                commands::capture_windows,
                commands::choose_window,
                commands::set_control_settings,
                commands::tool_server,
                commands::set_tool_server,
                commands::new_tool_server_port,
                commands::tool_server_token,
                commands::new_tool_server_token,
                commands::disconnect_program,
                commands::set_workstyle_settings,
                commands::roles,
                commands::set_roles,
                commands::set_chat_role,
                commands::my_commands,
                commands::set_my_commands,
                commands::hooks,
                commands::set_hooks,
                commands::prompts,
                commands::set_prompts,
                commands::unattended,
                commands::save_schedule,
                commands::remove_schedule,
                commands::pause_schedule,
                commands::run_schedule_now,
                commands::set_away_updates,
                commands::set_may_ask,
                commands::set_takes_work,
                commands::skills,
                commands::open_skills_folder,
                commands::open_skill_folder,
                commands::user_instructions,
                commands::set_user_instructions,
                commands::open_user_instructions,
                commands::instruction_uses,
                commands::chat_access,
                commands::pending_plans,
                commands::site_sizes,
                commands::set_default_access,
                commands::set_chat_access,
                commands::set_chat_tools,
                commands::set_plan_mode,
                commands::answer_plan,
                commands::set_site_result_chars,
                commands::self_check,
                commands::probe_chat,
                crate::sites::sites_overview,
                crate::sites::open_site,
                commands::rename_pairing,
                commands::todo_lists,
                commands::watches,
                commands::stop_watch,
                commands::resume_task,
                commands::stop_call,
                commands::find_program,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let view = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
            .build()
            .unwrap();
        Window {
            view,
            core,
            _data: data,
            _app: app,
        }
    }

    /// The window over a running engine.
    fn open() -> Window {
        let w = Window::without_engine();
        tauri::async_runtime::block_on(w.core.start()).unwrap();
        w
    }

    /// What the window's `invoke(cmd, args)` gets back.
    fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let url = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        get_ipc_response(
            &self.view,
            InvokeRequest {
                cmd: cmd.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: url.parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(args),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .map(|b| b.deserialize::<Value>().unwrap())
    }

    fn get(&self, cmd: &str, args: Value) -> Value {
        match self.call(cmd, args) {
            Ok(v) => v,
            Err(e) => panic!("{cmd}: {e}"),
        }
    }

    /// The code of the error a command answers with. A command that was
    /// called wrongly answers with text instead, which fails here.
    fn code(&self, cmd: &str, args: Value) -> String {
        match self.call(cmd, args) {
            Ok(v) => panic!("{cmd} worked: {v}"),
            Err(e) => e["code"]
                .as_str()
                .unwrap_or_else(|| panic!("{cmd}: {e}"))
                .to_owned(),
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        tauri::async_runtime::block_on(self.core.shutdown());
    }
}

fn preview_token() -> String {
    "A".repeat(43)
}

/// Every command that needs the engine, with arguments as the window sends
/// them. `settings` holds what the getters of a running engine answered.
fn engine_commands(settings: &Value) -> Vec<(&'static str, Value)> {
    let path = if cfg!(windows) { "C:/x" } else { "/x" };
    let decision = json!({"task": "t1", "calls": [{"call_id": "c1", "preview": preview_token(), "risk": "write", "effects": []}], "allow": false, "remember": "once"});
    vec![
        ("status", json!({})),
        ("scopes", json!({})),
        ("approvals", json!({})),
        ("history", json!({})),
        ("journal", json!({"task": "t1"})),
        ("start_pairing", json!({})),
        ("cancel_pairing", json!({})),
        ("unlock_pairing", json!({})),
        ("unpair", json!({})),
        ("rename_pairing", json!({"name": "Desk"})),
        ("todo_lists", json!({})),
        ("watches", json!({})),
        ("stop_watch", json!({"id": "w1"})),
        ("add_folder", json!({"path": path, "access": "read"})),
        (
            "set_folder_access",
            json!({"path": path, "access": "read_write"}),
        ),
        ("remove_folder", json!({"path": path})),
        ("folder_removal", json!({"path": path})),
        ("decide", json!({"input": decision})),
        ("undo", json!({"task": "t1", "step": 1})),
        ("stop_task", json!({"task": "t1"})),
        ("resume_task", json!({"task": "t1"})),
        ("stop_call", json!({"task": "t1", "call_id": "c1"})),
        ("find_program", json!({"name": "node"})),
        ("set_mode", json!({"mode": "manual"})),
        ("mode_would_run", json!({"mode": "auto"})),
        ("set_commands", json!({"path": path, "on": true})),
        ("processes", json!({})),
        ("process_output", json!({"id": "p1", "from": 1, "max": 10})),
        ("stop_process", json!({"id": "p1"})),
        ("restart_process", json!({"id": "p1"})),
        ("tell_about_process", json!({"id": "p1", "note": "Look."})),
        ("more_time", json!({"id": "p1", "secs": 60})),
        ("to_background", json!({"id": "p1"})),
        ("set_process_limit", json!({"id": "p1", "secs": null})),
        (
            "set_process_settings",
            json!({"settings": settings["process"]}),
        ),
        ("clear_process_logs", json!({})),
        ("open_process_log", json!({"task": "t1", "step": 1})),
        ("mcp_config", json!({})),
        ("set_mcp_config", json!({"config": settings["mcp"]})),
        ("mcp_servers", json!({})),
        ("reconnect_mcp_server", json!({"name": "none"})),
        ("prepare_sign_in", json!({"name": "none"})),
        (
            "start_sign_in",
            json!({"name": "none", "client_id": null, "client_secret": null, "accept_apart": false}),
        ),
        ("cancel_sign_in", json!({"name": "none"})),
        ("sign_out_server", json!({"name": "none"})),
        (
            "set_attachment_settings",
            json!({"settings": settings["attachment"]}),
        ),
        ("web_settings", json!({})),
        ("set_web_settings", json!({"settings": settings["web"]})),
        (
            "set_safety_settings",
            json!({"settings": settings["safety"]}),
        ),
        ("command_rules", json!({})),
        (
            "add_command_rule",
            json!({"draft": {"program": "node", "scope": "exact", "args": ["-v"]}}),
        ),
        ("remove_command_rule", json!({"id": "r1"})),
        (
            "allow_command_always",
            json!({"task": "t1", "call_id": "c1", "preview": preview_token(), "any_args": false}),
        ),
        ("set_extra_tools", json!({"settings": settings["extra"]})),
        ("capture_windows", json!({})),
        (
            "choose_window",
            json!({"task": "t1", "call_id": "c1", "window": 1}),
        ),
        (
            "set_control_settings",
            json!({"settings": {"enabled": false, "allow_send": false, "allow_mode_switch": true}}),
        ),
        ("tool_server", json!({})),
        ("set_tool_server", json!({"on": false})),
        ("new_tool_server_port", json!({})),
        ("tool_server_token", json!({})),
        ("new_tool_server_token", json!({})),
        ("disconnect_program", json!({"id": "program:1"})),
        (
            "set_workstyle_settings",
            json!({"settings": settings["workstyle"]}),
        ),
        ("roles", json!({})),
        ("set_roles", json!({"roles": []})),
        ("set_chat_role", json!({"chat": "chat1", "role": null})),
        ("my_commands", json!({})),
        ("set_my_commands", json!({"commands": []})),
        ("hooks", json!({})),
        ("set_hooks", json!({"hooks": []})),
        ("prompts", json!({})),
        ("set_prompts", json!({"prompts": []})),
        ("unattended", json!({})),
        (
            "save_schedule",
            json!({"draft": {"name": "Morning", "text": "Good morning", "site": "chatgpt", "chat": "chat1", "when": {"kind": "hours", "hours": 2}}}),
        ),
        ("remove_schedule", json!({"id": "s1"})),
        ("pause_schedule", json!({"id": "s1", "paused": true})),
        ("run_schedule_now", json!({"id": "s1"})),
        ("set_away_updates", json!({"chat": "chat1", "on": true})),
        ("set_may_ask", json!({"chat": "chat1", "on": true})),
        ("set_takes_work", json!({"chat": "chat1", "on": true})),
        ("skills", json!({})),
        // These three open a folder or a file when they work. They are called
        // here only, where there is no engine to name one.
        ("open_skills_folder", json!({})),
        ("open_skill_folder", json!({"folder": "none"})),
        ("open_user_instructions", json!({})),
        ("user_instructions", json!({})),
        ("set_user_instructions", json!({"text": ""})),
        ("instruction_uses", json!({})),
        ("chat_access", json!({})),
        ("pending_plans", json!({})),
        ("site_sizes", json!({})),
        ("set_default_access", json!({"level": "full"})),
        (
            "set_chat_access",
            json!({"chat": "chat1", "level": "read_only"}),
        ),
        (
            "set_chat_tools",
            json!({"chat": "chat1", "group": "web", "on": false}),
        ),
        ("set_plan_mode", json!({"chat": "chat1", "on": true})),
        (
            "answer_plan",
            json!({"chat": "chat1", "seq": 1, "approve": true, "note": null}),
        ),
        (
            "set_site_result_chars",
            json!({"site": "chatgpt", "chars": null}),
        ),
        ("self_check", json!({})),
        ("probe_chat", json!({"tab": 1})),
        ("sites_overview", json!({})),
        ("open_site", json!({"site": "chatgpt"})),
    ]
}

/// The settings as a running engine reports them.
fn settings_of(w: &Window) -> Value {
    let s = w.get("snapshot", json!({}));
    json!({
        "process": s["process_settings"],
        "attachment": s["attachment_settings"],
        "safety": s["safety_settings"],
        "workstyle": s["workstyle_settings"],
        "extra": s["extra_tools"],
        "web": w.get("web_settings", json!({})),
        "mcp": w.get("mcp_config", json!({})),
    })
}

#[test]
fn before_the_engine_runs_every_command_that_needs_it_says_so() {
    let settings = settings_of(&Window::open());
    let w = Window::without_engine();
    for (cmd, args) in engine_commands(&settings) {
        assert_eq!(w.code(cmd, args), "engine_down", "{cmd}");
    }
}

/// A call with what it needs left out is answered by the bridge, in text, and
/// runs nothing: there is no engine here, so a command that ran would answer
/// with `engine_down`.
#[test]
fn a_call_that_leaves_out_what_a_command_needs_runs_nothing() {
    let settings = settings_of(&Window::open());
    let w = Window::without_engine();
    let kept_here = [
        "set_close_window",
        "set_start_in_tray",
        "set_look",
        "set_look_for_updates",
        "set_notify_when_hidden",
    ];
    let with_arguments = engine_commands(&settings)
        .into_iter()
        .filter(|(_, args)| *args != json!({}))
        .map(|(cmd, _)| cmd)
        // A name that is left out is one that is taken away.
        .filter(|cmd| *cmd != "rename_pairing")
        .chain(kept_here);
    for cmd in with_arguments {
        match w.call(cmd, json!({})) {
            Err(Value::String(why)) => assert!(why.contains(cmd), "{cmd}: {why}"),
            other => panic!("{cmd}: {other:?}"),
        }
    }
}

#[test]
fn the_window_reads_an_empty_app_and_can_send_every_setting_back() {
    let w = Window::open();
    for list in [
        "scopes",
        "approvals",
        "history",
        "todo_lists",
        "watches",
        "processes",
        "mcp_servers",
        "command_rules",
        "my_commands",
        "instruction_uses",
        "chat_access",
        "pending_plans",
    ] {
        assert_eq!(w.get(list, json!({})), json!([]), "{list}");
    }
    assert_eq!(w.get("journal", json!({"task": "t1"})), json!([]));
    assert_eq!(w.get("status", json!({}))["connected"], false);
    assert_eq!(w.get("hooks", json!({}))["hooks"], json!([]));
    assert_eq!(w.get("user_instructions", json!({})), "");
    assert_eq!(w.get("clear_process_logs", json!({})), 0);
    assert!(w.get("unattended", json!({})).is_object());
    assert!(w.get("skills", json!({})).is_array());
    // Three roles come ready, to use or to change.
    assert_eq!(w.get("roles", json!({})).as_array().unwrap().len(), 3);
    assert_eq!(w.get("prompts", json!({}))[0]["name"], "explain");
    assert!(w.get("site_sizes", json!({})).is_array());
    let sites = w.get("sites_overview", json!({}));
    assert_eq!(sites, json!({"sites": [], "chats": [], "probes": []}));
    let check = w.get("self_check", json!({}));
    assert_eq!(check.as_array().unwrap().len(), 4, "{check}");
    assert_eq!(w.get("probe_chat", json!({"tab": 5})), Value::Null);
    assert_eq!(
        w.get("find_program", json!({"name": "no-such-program-here"})),
        Value::Null
    );

    let before = settings_of(&w);
    for (set, key) in [
        ("set_process_settings", "process"),
        ("set_attachment_settings", "attachment"),
        ("set_safety_settings", "safety"),
        ("set_web_settings", "web"),
        ("set_extra_tools", "extra"),
        ("set_workstyle_settings", "workstyle"),
    ] {
        assert_eq!(
            w.get(set, json!({"settings": before[key]})),
            before[key],
            "{set}"
        );
    }
    w.get("set_mcp_config", json!({"config": before["mcp"]}));
    assert_eq!(settings_of(&w), before);
}

#[test]
fn folders_are_granted_changed_and_taken_back_from_the_window() {
    let w = Window::open();
    let shared = tempfile::tempdir().unwrap();
    let dir = shared.path().to_string_lossy().replace('\\', "/");
    let added = w.get("add_folder", json!({"path": dir, "access": "read_write"}));
    let path = added["path"].as_str().unwrap().to_owned();
    assert_eq!(added["access"], "read_write");
    assert_eq!(
        w.get("set_commands", json!({"path": path, "on": true}))["commands"],
        true
    );
    assert_eq!(
        w.get("set_folder_access", json!({"path": path, "access": "read"}))["access"],
        "read"
    );
    assert_eq!(
        w.get("folder_removal", json!({"path": path}))["changes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(w.get("scopes", json!({}))[0]["path"], path.as_str());
    w.get("remove_folder", json!({"path": path}));
    assert_eq!(w.get("scopes", json!({})), json!([]));
    assert_eq!(w.code("remove_folder", json!({"path": path})), "changed");

    // A location longer than the system takes is refused before it goes on.
    let long = format!("C:/{}", "a".repeat(crate::validate::MAX_PATH_CHARS));
    for (cmd, args) in [
        ("add_folder", json!({"path": long, "access": "read"})),
        ("set_folder_access", json!({"path": long, "access": "read"})),
        ("remove_folder", json!({"path": long})),
        ("folder_removal", json!({"path": long})),
        ("set_commands", json!({"path": long, "on": true})),
    ] {
        assert_eq!(w.code(cmd, args), "invalid", "{cmd}");
    }
}

#[test]
fn what_the_window_chooses_is_read_back() {
    let w = Window::open();
    assert_eq!(w.get("language", json!({})), Value::Null);
    w.get("set_language", json!({"value": "pt-BR"}));
    assert_eq!(w.get("language", json!({})), "pt-BR");
    for bad in ["x", "a b", "../../etc", "abcdefghijklmnopq"] {
        assert_eq!(
            w.code("set_language", json!({"value": bad})),
            "invalid",
            "{bad}"
        );
    }
    assert_eq!(w.get("language", json!({})), "pt-BR", "nothing was changed");
    w.get("set_language", json!({"value": null}));
    assert_eq!(w.get("language", json!({})), Value::Null);

    w.get("set_close_window", json!({"value": "tray"}));
    w.get("set_start_in_tray", json!({"value": true}));
    w.get("set_look_for_updates", json!({"value": false}));
    w.get("set_notify_when_hidden", json!({"value": false}));
    let look = json!({"style": "still", "text": "large", "theme": "dark", "spacing": "compact"});
    w.get("set_look", json!({"value": look}));
    w.get("dismiss_bypass_ended", json!({}));
    let s = w.get("snapshot", json!({}));
    assert_eq!(s["close_window"], "tray");
    assert_eq!(s["start_in_tray"], true);
    assert_eq!(s["look_for_updates"], false);
    assert_eq!(s["notify_when_hidden"], false);
    assert_eq!(s["look"], look);
    assert_eq!(s["bypass_ended"], false);
    // Asked of the system, which has no entry of that name.
    assert_eq!(s["start_at_login"], false);
    assert_eq!(
        w.get("update_state", json!({})),
        json!({"state": "not_set_up"})
    );

    assert_eq!(w.get("set_mode", json!({"mode": "auto"})), "auto");
    assert_eq!(w.get("mode_would_run", json!({"mode": "bypass"})), 0);
    assert_eq!(w.get("status", json!({}))["mode"], "auto");
}

#[test]
fn pairing_and_the_tool_server_are_driven_from_the_window() {
    let w = Window::open();
    let code = w.get("start_pairing", json!({}))["code"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(w.get("status", json!({}))["pairing"]["code"], code.as_str());
    assert_eq!(w.get("cancel_pairing", json!({})), true);
    assert_eq!(w.get("cancel_pairing", json!({})), false);
    assert_eq!(w.get("unlock_pairing", json!({})), false);
    assert_eq!(w.get("unpair", json!({})), false);
    assert_eq!(w.code("rename_pairing", json!({"name": "Desk"})), "changed");
    assert_eq!(
        w.code("rename_pairing", json!({"name": "x".repeat(41)})),
        "invalid"
    );

    let off = w.get("tool_server", json!({}));
    assert_eq!(off["enabled"], false);
    let on = w.get("set_tool_server", json!({"on": true}));
    assert_eq!(on["enabled"], true);
    let token = w.get("tool_server_token", json!({}));
    w.get("new_tool_server_token", json!({}));
    assert_ne!(w.get("tool_server_token", json!({})), token);
    assert_eq!(
        w.get("new_tool_server_port", json!({}))["programs"],
        json!([])
    );
    assert_eq!(
        w.get("disconnect_program", json!({"id": "program:gone"}))["programs"],
        json!([])
    );
    assert_eq!(
        w.get("set_tool_server", json!({"on": false}))["enabled"],
        false
    );
    let control = w.get(
        "set_control_settings",
        json!({"settings": {"enabled": false, "allow_send": true, "allow_mode_switch": true}}),
    );
    assert_eq!(control["allow_send"], false, "never on while it is off");
    assert_eq!(control["endpoint"], Value::Null);
}

#[test]
fn the_users_own_lists_are_saved_and_read_back() {
    let w = Window::open();
    let prompts = json!([{"name": "review", "text": "Review {input}."}]);
    w.get("set_prompts", json!({"prompts": prompts}));
    assert_eq!(w.get("prompts", json!({})), prompts);
    let roles =
        json!([{"name": "Reader", "words": "Only read.", "access": "read_only", "off": ["web"]}]);
    w.get("set_roles", json!({"roles": roles}));
    assert_eq!(w.get("roles", json!({})), roles);
    // A role the user does not have cannot be given to a chat.
    assert_eq!(
        w.code("set_chat_role", json!({"chat": "chat1", "role": "Nobody"})),
        "refused"
    );
    w.get("set_chat_role", json!({"chat": "chat1", "role": "Reader"}));
    w.get("set_user_instructions", json!({"text": "Answer briefly."}));
    assert_eq!(w.get("user_instructions", json!({})), "Answer briefly.");

    let rule = w.get(
        "add_command_rule",
        json!({"draft": {"program": "node", "scope": "exact", "args": ["-v"]}}),
    );
    assert_eq!(w.get("command_rules", json!({})), json!([rule]));
    assert_eq!(
        w.get("remove_command_rule", json!({"id": rule["id"]})),
        true
    );
    assert_eq!(w.get("command_rules", json!({})), json!([]));

    // A schedule for a chat Galamay has never seen is not kept.
    assert_eq!(
        w.code(
            "save_schedule",
            json!({"draft": {"name": "Morning", "text": "Good morning", "site": "chatgpt", "chat": "chat1", "when": {"kind": "hours", "hours": 2}}}),
        ),
        "refused"
    );
    assert_eq!(w.get("unattended", json!({}))["schedules"], json!([]));
}

#[test]
fn what_is_not_there_is_refused_in_the_form_the_window_reads() {
    let w = Window::open();
    // Each answers `{code, message}`, with a sentence for the user.
    for (cmd, args) in [
        ("stop_watch", json!({"id": "w1"})),
        // This engine reaches no screen.
        ("capture_windows", json!({})),
        ("stop_process", json!({"id": "p9"})),
        ("restart_process", json!({"id": "p9"})),
        ("more_time", json!({"id": "p9", "secs": 60})),
        ("to_background", json!({"id": "p9"})),
        ("set_process_limit", json!({"id": "p9", "secs": 60})),
        ("tell_about_process", json!({"id": "p9", "note": "Look."})),
        ("open_process_log", json!({"task": "t1", "step": 1})),
        ("open_skill_folder", json!({"folder": "none"})),
        ("reconnect_mcp_server", json!({"name": "none"})),
        ("prepare_sign_in", json!({"name": "none"})),
        ("open_site", json!({"site": "chatgpt"})),
        ("resume_task", json!({"task": "t1"})),
        ("stop_call", json!({"task": "t1", "call_id": "c1"})),
    ] {
        match w.call(cmd, args) {
            Err(e) => {
                let message = e["message"].as_str().unwrap_or_default();
                assert!(e["code"].is_string(), "{cmd}: {e}");
                assert!(message.ends_with(['.', '!', '?']), "{cmd}: {e}");
            }
            Ok(v) => panic!("{cmd} worked: {v}"),
        }
    }
    w.get("cancel_sign_in", json!({"name": "none"}));
}

#[test]
fn try_again_starts_the_engine_and_says_where_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("data");
    std::fs::write(&file, b"not a folder").unwrap();
    let core = AppCore::new(
        &file,
        CoreOptions {
            port: Some(0),
            elevated: Some(false),
            ..CoreOptions::default()
        },
    );
    let app = mock_builder()
        .manage(core.clone())
        .invoke_handler(tauri::generate_handler![commands::retry_start])
        .build(mock_context(noop_assets()))
        .unwrap();
    let view = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .unwrap();
    let w = Window {
        view,
        core,
        _data: dir,
        _app: app,
    };
    let failed = w.get("retry_start", json!({}));
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["kind"], "data_folder");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(w.get("retry_start", json!({}))["state"], "running");
}

// ----------------------------------------------------------------------
// Closing and quitting. The window in memory cannot be seen or hidden, so
// these look at what the window is told and whether the engine stops.

/// What the window was told, by the type of each event.
type Told = Arc<Mutex<Vec<String>>>;

impl Window {
    /// Opens the event stream as the page does when it has loaded.
    fn listen(&self) -> Told {
        let told = Told::default();
        let seen = told.clone();
        let app = self.view.app_handle().clone();
        let hub = app.state::<Hub>();
        let channel = tauri::ipc::Channel::new(move |body| {
            let tauri::ipc::InvokeResponseBody::Json(text) = body else {
                panic!("an event is JSON");
            };
            let e: Value = serde_json::from_str(&text).unwrap();
            seen.lock()
                .unwrap()
                .push(e["kind"].as_str().unwrap().to_owned());
            Ok(())
        });
        commands::subscribe(app.clone(), hub, channel);
        told
    }

    /// Forwards what the core says to the window, as the app does.
    fn pump(&self) {
        let app = self.view.app_handle().clone();
        tauri::async_runtime::spawn(shell::pump(app, self.core.clone(), self.core.subscribe()));
    }

    fn quits(&self) -> bool {
        until(|| self.core.is_quitting() && !self.core.engine_may_be_running())
    }
}

fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn has(told: &Told, what: &str) -> bool {
    told.lock().unwrap().iter().any(|t| t == what)
}

#[test]
fn closing_the_window_asks_and_the_answer_is_kept_when_the_user_says_so() {
    let w = Window::open();
    w.pump();
    let told = w.listen();
    shell::close_main(w.view.app_handle(), &w.core);
    assert!(until(|| has(&told, "close_requested")));
    assert!(!w.core.is_quitting());
    let answer = |choice, remember| {
        let app = w.view.app_handle();
        commands::answer_close(app.clone(), app.state(), choice, remember);
    };
    answer(commands::CloseChoice::Hide, false);
    assert_eq!(w.core.close_window(), CloseWindow::Ask);
    answer(commands::CloseChoice::Hide, true);
    assert_eq!(w.core.close_window(), CloseWindow::Tray);
    // Now it is hidden without a question, and the engine goes on.
    told.lock().unwrap().clear();
    shell::close_main(w.view.app_handle(), &w.core);
    assert!(!w.core.is_quitting());
    answer(commands::CloseChoice::Quit, true);
    assert_eq!(w.core.close_window(), CloseWindow::Quit);
    assert!(w.quits());
    assert!(!has(&told, "close_requested"));
    // Asked again while it quits: nothing more happens.
    shell::request_quit(w.view.app_handle());
    shell::quit(w.view.app_handle());
}

#[test]
fn closing_the_window_quits_when_nothing_runs_behind_it_or_settings_says_so() {
    // The start failed: its data folder is a file.
    let data = tempfile::tempdir().unwrap();
    let file = data.path().join("data");
    std::fs::write(&file, b"not a folder").unwrap();
    let w = Window::over(data, &file);
    assert!(tauri::async_runtime::block_on(w.core.start()).is_err());
    shell::close_main(w.view.app_handle(), &w.core);
    assert!(w.quits());
    // It has not started yet: the window is only hidden.
    let w = Window::without_engine();
    shell::close_main(w.view.app_handle(), &w.core);
    assert!(!w.core.is_quitting());
    let w = Window::open();
    w.core.set_close_window(CloseWindow::Quit).unwrap();
    shell::close_main(w.view.app_handle(), &w.core);
    assert!(w.quits());
}

#[test]
fn quitting_from_the_window_stops_the_engine_with_and_without_a_question() {
    for confirmed in [None, Some(false), Some(true)] {
        let w = Window::open();
        let told = w.listen();
        commands::quit_app(w.view.app_handle().clone(), confirmed);
        // None of the AI's processes run, so nothing is asked.
        assert!(w.quits(), "{confirmed:?}");
        assert!(!has(&told, "quit_requested"));
    }
}

#[test]
fn events_reach_the_window_in_their_order_and_missed_ones_make_it_read_again() {
    let w = Window::open();
    let told = w.listen();
    let run = |events: Vec<UiEvent>, room: usize| {
        told.lock().unwrap().clear();
        let (tx, rx) = tokio::sync::broadcast::channel(room);
        for e in events {
            tx.send(e).unwrap();
        }
        drop(tx);
        let app = w.view.app_handle().clone();
        tauri::async_runtime::block_on(shell::pump(app, w.core.clone(), rx));
        told.lock().unwrap().clone()
    };
    let failed = UiEvent::EngineState {
        engine: EngineView::Failed {
            kind: crate::model::FailureKind::DataFolder,
            message: "no".into(),
            detail: String::new(),
        },
    };
    let closed = UiEvent::Engine {
        event: galamay_engine::EngineEvent::ApprovalClosed { task: "t".into() },
    };
    let notice = UiEvent::Engine {
        event: galamay_engine::EngineEvent::ProcessNotice {
            id: "p".into(),
            what: "ended".into(),
        },
    };
    let all = run(vec![failed, closed, notice, UiEvent::ShowApprovals], 8);
    assert_eq!(all, ["engine_state", "engine", "engine", "show_approvals"]);
    let lost = run(vec![UiEvent::ShowApprovals; 3], 1);
    assert_eq!(lost, ["resync", "show_approvals"]);
}

#[test]
fn the_window_says_which_language_it_shows() {
    let w = Window::open();
    let app = w.view.app_handle();
    let choose = |code: &str, words| {
        tauri::async_runtime::block_on(commands::use_language(
            app.clone(),
            app.state(),
            code.to_owned(),
            words,
        ))
    };
    let words = crate::notify::tests::words();
    choose("de", Some(words.clone())).unwrap();
    assert_eq!(w.core.native_words().unwrap().open, words.open);
    let mut empty = words;
    empty.open.clear();
    assert!(choose("fr", Some(empty)).is_err());
    assert!(choose("not a language", None).is_err());
    assert_eq!(w.core.native_words().unwrap().open, "auf");
    choose("en", None).unwrap();
    assert!(w.core.native_words().is_none());
}

#[test]
fn the_title_bars_buttons_say_whether_the_window_fills_the_screen() {
    let w = Window::without_engine();
    let press = |a| commands::window_control(w.view.clone(), a).unwrap();
    // The window in memory never fills the screen.
    assert!(!press(commands::WindowAction::Minimize));
    assert!(press(commands::WindowAction::Maximize));
    assert!(!press(commands::WindowAction::Drag));
}

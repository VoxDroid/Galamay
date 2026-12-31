//! The commands as the window calls them: over Tauri's message channel, by
//! name and with the argument names `src/lib/backend.ts` sends, on a mock
//! runtime (no window is made) and a real engine over a temporary data
//! folder.
//!
//! What would open a browser, a folder or a file, or show the folder picker,
//! is only written down (see `fakes`). The command that writes the sign-in
//! entry is left out here; it is tried in `autostart`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tauri::Manager as _;
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri_plugin_dialog::FilePath;
use tempfile::TempDir;

use crate::autostart::Autostart;
use crate::commands::{self, Hub};
use crate::common::Env;
use crate::core::{AppCore, CoreOptions};
use crate::fakes::{self, Asked, Fakes, until};
use crate::model::{DecideInput, EngineView, ShownCall, UiEvent};
use crate::notify::Notified;
use crate::shell::{self, StartHidden};
use crate::store::CloseWindow;
use crate::system::WindowAsk;
use crate::updates::Updates;

mod work_tests;

struct Window {
    view: tauri::WebviewWindow<MockRuntime>,
    core: Arc<AppCore>,
    fakes: Fakes,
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
        Window::around(core, data)
    }

    /// The window over an engine a test already has.
    fn around(core: Arc<AppCore>, data: TempDir) -> Window {
        let fakes = Fakes::default();
        let app = mock_builder()
            .manage(core.clone())
            .manage(fakes.clone())
            .manage(fakes::system::<MockRuntime>())
            .manage(Hub::default())
            .manage(Updates::new(false))
            .manage(Notified::default())
            .manage(StartHidden::default())
            // A name no sign-in entry has; it is only ever asked about.
            .manage(Autostart::new("Galamay (no entry has this name)", &[]))
            .invoke_handler(shell::handler())
            .build(mock_context(noop_assets()))
            .unwrap();
        let view = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
            .build()
            .unwrap();
        Window {
            view,
            core,
            fakes,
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
        ("stop_all", json!({})),
        ("task_todo", json!({"task": "t1"})),
        ("open_port", json!({"port": 3000})),
        ("resume_task", json!({"task": "t1"})),
        ("stop_call", json!({"task": "t1", "call_id": "c1"})),
        ("find_program", json!({"name": "node"})),
        ("detect_programs", json!({})),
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

/// Every command the window has, as `shell` registers them.
fn every_command() -> Vec<&'static str> {
    let source = include_str!("shell.rs");
    let from = source.split("tauri::generate_handler![").nth(1).unwrap();
    from.split(']')
        .next()
        .unwrap()
        .split(',')
        .filter_map(|name| name.trim().rsplit("::").next())
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn a_command_asked_for_before_the_program_is_set_up_is_refused_and_does_nothing() {
    let fakes = Fakes::default();
    // Only what stands for the system, so that nothing outside can happen.
    let app = mock_builder()
        .manage(fakes.clone())
        .manage(fakes::system::<MockRuntime>())
        .manage(Updates::new(false))
        .invoke_handler(shell::handler())
        .build(mock_context(noop_assets()))
        .unwrap();
    let view = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .unwrap();
    let data = tempfile::tempdir().unwrap();
    let core = AppCore::new(data.path(), fakes::options());
    let w = Window {
        view,
        core,
        fakes,
        _data: data,
        _app: app,
    };
    let names = every_command();
    assert!(names.len() > 100, "{names:?}");
    let mut ran = Vec::new();
    for cmd in names {
        // Quitting is the one command that takes the engine's presence for
        // granted: the window that sends it exists only once that is there.
        if cmd == "quit_app" {
            continue;
        }
        match w.call(cmd, json!({})) {
            Err(Value::String(why)) => assert!(why.contains(cmd), "{cmd}: {why}"),
            _ => ran.push(cmd),
        }
    }
    // These need nothing of the program but the system, or what is known of updates.
    assert_eq!(
        ran,
        ["update_state", "open_project_page", "open_newest_release"]
    );
    assert!(
        matches!(&w.fakes.asked()[..], [Asked::Start(..), Asked::Start(..)]),
        "{:?}",
        w.fakes.asked()
    );
}

#[test]
fn a_call_that_leaves_out_any_one_thing_a_command_needs_runs_nothing() {
    let settings = settings_of(&Window::open());
    let w = Window::without_engine();
    let mut optional = Vec::new();
    for (cmd, args) in engine_commands(&settings) {
        for key in args.as_object().unwrap().keys() {
            let mut short = args.clone();
            short.as_object_mut().unwrap().remove(key);
            match w.call(cmd, short) {
                Err(Value::String(why)) => {
                    assert!(why.contains(cmd) && why.contains(key), "{cmd}: {why}");
                }
                // One that may be left out: the command went on without it.
                Err(e) if e["code"] == "engine_down" => optional.push(format!("{cmd} {key}")),
                other => panic!("{cmd} without {key}: {other:?}"),
            }
            // Nor does one that gives it something of another kind.
            let mut odd = args.clone();
            odd[key.as_str()] = json!([[null]]);
            match w.call(cmd, odd) {
                Err(Value::String(why)) => {
                    assert!(why.contains(cmd) && why.contains(key), "{cmd}: {why}");
                }
                other => panic!("{cmd} with an odd {key}: {other:?}"),
            }
        }
    }
    assert_eq!(
        optional,
        [
            "rename_pairing name",
            "undo step",
            "set_process_limit secs",
            "start_sign_in client_id",
            "start_sign_in client_secret",
            "set_chat_role role",
            "answer_plan note",
            "set_site_result_chars chars",
        ]
    );
    assert_eq!(w.fakes.asked(), []);
}

#[test]
fn the_commands_of_the_program_itself_need_their_arguments_too() {
    let w = Window::without_engine();
    let whole = [
        ("answer_close", json!({"choice": "hide", "remember": true})),
        ("set_start_at_login", json!({"on": false})),
        ("use_language", json!({"code": "de", "words": null})),
        ("subscribe", json!({"on_event": "__CHANNEL__:7"})),
    ];
    for (cmd, args) in whole {
        for key in args.as_object().unwrap().keys() {
            let mut short = args.clone();
            short.as_object_mut().unwrap().remove(key);
            match w.call(cmd, short) {
                Err(Value::String(why)) => {
                    assert!(why.contains(cmd) && why.contains(key), "{cmd}: {why}");
                }
                // The words of a language that has none may be left out.
                Ok(Value::Null) if key == "words" => {}
                other => panic!("{cmd} without {key}: {other:?}"),
            }
            let mut odd = args.clone();
            odd[key.as_str()] = json!([[null]]);
            match w.call(cmd, odd) {
                Err(Value::String(why)) => {
                    assert!(why.contains(cmd) && why.contains(key), "{cmd}: {why}");
                }
                other => panic!("{cmd} with an odd {key}: {other:?}"),
            }
        }
    }
    // Only the call that went on did anything: the tray took the language.
    assert!(
        matches!(&w.fakes.asked()[..], [Asked::Tray(_), Asked::Tray(_)]),
        "{:?}",
        w.fakes.asked()
    );
}

#[test]
fn the_snapshot_is_refused_while_the_sign_in_entry_is_not_set_up() {
    let data = tempfile::tempdir().unwrap();
    let app = mock_builder()
        .manage(AppCore::new(data.path(), fakes::options()))
        .invoke_handler(shell::handler())
        .build(mock_context(noop_assets()))
        .unwrap();
    let view = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .unwrap();
    let core = app.state::<Arc<AppCore>>().inner().clone();
    let w = Window {
        view,
        core,
        fakes: Fakes::default(),
        _data: data,
        _app: app,
    };
    let why = w.call("snapshot", json!({})).unwrap_err();
    let why = why.as_str().unwrap();
    assert!(
        why.contains("snapshot") && why.contains("autostart"),
        "{why}"
    );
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
    // What is there differs from computer to computer; the ids do not.
    let programs = w.get("detect_programs", json!({}));
    let mut ids: Vec<&str> = programs
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "blender",
            "browser",
            "chrome",
            "documents",
            "figma",
            "roblox"
        ]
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
    // Read and write with the commands named: set in the same step. Read only
    // takes none, whatever is named.
    let raised = w.get(
        "set_folder_access",
        json!({"path": path, "access": "read_write", "commands": false}),
    );
    assert_eq!(raised["access"], "read_write");
    assert_eq!(raised["commands"], false);
    let lowered = w.get(
        "set_folder_access",
        json!({"path": path, "access": "read", "commands": true}),
    );
    assert_eq!(lowered["access"], "read");
    assert_eq!(lowered["commands"], false);
    // Commands are yes, no or not named.
    let wrong = json!({"path": path, "access": "read_write", "commands": "yes"});
    assert!(w.call("set_folder_access", wrong).is_err());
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
    w.get("dismiss_open_offer", json!({}));
    let s = w.get("snapshot", json!({}));
    assert_eq!(s["close_window"], "tray");
    assert_eq!(s["start_in_tray"], true);
    assert_eq!(s["look_for_updates"], false);
    assert_eq!(s["notify_when_hidden"], false);
    assert_eq!(s["look"], look);
    assert_eq!(s["open_offer"], false);
    // Asked of the system, which has no entry of that name.
    assert_eq!(s["start_at_login"], false);
    assert_eq!(
        w.get("update_state", json!({})),
        json!({"state": "not_set_up"})
    );

    assert_eq!(w.get("take_open_defaults", json!({})), "bypass");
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
        ("open_port", json!({"port": 9})),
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
        fakes: Fakes::default(),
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

fn has(told: &Told, what: &str) -> bool {
    told.lock().unwrap().iter().any(|t| t == what)
}

#[test]
fn closing_the_window_asks_and_the_answer_is_kept_when_the_user_says_so() {
    let w = Window::open();
    w.core.set_close_window(CloseWindow::Ask).unwrap();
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
            name: "p1".into(),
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
    // The window in memory never fills the screen.
    let press = |a: &str| w.get("window_control", json!({"action": a}));
    assert_eq!(press("minimize"), false);
    assert_eq!(press("maximize"), true);
    assert_eq!(press("drag"), false);
    // Last: the window goes away with it.
    assert_eq!(press("close"), false);
}

#[test]
fn the_folder_the_user_picks_is_given_back_and_grants_nothing() {
    let w = Window::without_engine();
    // Nothing chosen, and a picker that goes without a word.
    for picks in [Some(None), None] {
        w.fakes.answers().picks = picks;
        assert_eq!(w.get("pick_folder", json!({})), Value::Null);
    }
    let folder = std::env::temp_dir();
    w.fakes.answers().picks = Some(Some(FilePath::Path(folder.clone())));
    let shown = folder.to_str().unwrap().replace('\\', "/");
    assert_eq!(w.get("pick_folder", json!({})), shown.as_str());
    // A place that is no folder on this computer.
    let url = "https://example.org/folder".parse().unwrap();
    w.fakes.answers().picks = Some(Some(FilePath::Url(url)));
    assert_eq!(w.code("pick_folder", json!({})), "invalid");
    // A name that is not valid text could not be sent back unchanged.
    w.fakes.answers().picks = Some(Some(FilePath::Path(not_text())));
    let why = w.call("pick_folder", json!({})).unwrap_err();
    assert_eq!(why["code"], "invalid");
    assert!(why["message"].as_str().unwrap().contains("not valid text"));
    assert_eq!(w.fakes.take(), vec![Asked::PickFolder; 5]);
}

fn not_text() -> std::path::PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        // Half of a surrogate pair.
        std::ffi::OsString::from_wide(&[0x61, 0xd800]).into()
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt as _;
        std::ffi::OsString::from_vec(vec![b'a', 0xff]).into()
    }
}

#[test]
fn a_second_folder_picker_is_not_opened_over_the_first() {
    let w = Window::without_engine();
    let app = w.view.app_handle().clone();
    app.state::<Hub>().picking.store(true, Ordering::SeqCst);
    assert_eq!(w.code("pick_folder", json!({})), "busy");
    assert_eq!(w.fakes.asked(), []);
    app.state::<Hub>().picking.store(false, Ordering::SeqCst);
    w.fakes.answers().picks = Some(None);
    assert_eq!(w.get("pick_folder", json!({})), Value::Null);
}

#[test]
fn without_the_updaters_key_nothing_is_looked_for_or_installed() {
    let w = Window::without_engine();
    assert_eq!(w.code("look_for_update", json!({})), "refused");
    assert_eq!(
        w.code("install_update", json!({"version": "9.9.9"})),
        "changed"
    );
}

/// What the system was asked to start, without the program's name.
fn opened(w: &Window) -> (String, String) {
    match w.fakes.take().as_slice() {
        [Asked::Start(parts, name)] => (parts.last().unwrap().clone(), name.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_projects_pages_are_the_only_ones_about_opens() {
    let w = Window::without_engine();
    w.get("open_project_page", json!({}));
    let page = commands::PROJECT_PAGE.to_owned();
    assert_eq!(opened(&w), (page.clone(), "the page".to_owned()));
    // The window has no say in the address.
    w.get(
        "open_newest_release",
        json!({"address": "https://evil.example/"}),
    );
    assert_eq!(
        opened(&w),
        (format!("{page}/releases/latest"), "the page".to_owned())
    );
    w.fakes.answers().start_fails = true;
    assert_eq!(w.code("open_project_page", json!({})), "failed");
}

#[test]
fn folders_and_files_of_galamays_own_are_opened_by_the_system() {
    let w = Window::open();
    w.get("open_skills_folder", json!({}));
    let (skills, name) = opened(&w);
    assert_eq!(name, "the folder");
    assert!(
        std::path::Path::new(&skills).is_dir(),
        "made first: {skills}"
    );

    let one = std::path::Path::new(&skills).join("tidy");
    std::fs::create_dir(&one).unwrap();
    std::fs::write(
        one.join("SKILL.md"),
        "---\nname: tidy\ndescription: Tidies.\n---\nTidy.\n",
    )
    .unwrap();
    let listed = w.get("skills", json!({}))[0]["folder"].clone();
    w.get("open_skill_folder", json!({"folder": listed}));
    let (folder, name) = opened(&w);
    assert_eq!(name, "the folder");
    assert_eq!(std::path::Path::new(&folder).file_name().unwrap(), "tidy");

    w.get("open_user_instructions", json!({}));
    let (file, name) = opened(&w);
    assert_eq!(name, "the file");
    assert!(std::path::Path::new(&file).is_file(), "made first: {file}");
}

#[test]
fn a_site_is_opened_at_the_address_the_extension_listed_for_it() {
    let mut env = tauri::async_runtime::block_on(Env::new());
    let client = tauri::async_runtime::block_on(async {
        let mut c = env.session().await;
        c.chat_ready(1).await;
        c.send(json!({"type": "sites", "sites": [
            {"id": "chatgpt", "name": "ChatGPT", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com/"}
        ]}))
        .await;
        c.send(json!({"type": "ping"})).await;
        c.expect_type("pong").await;
        c
    });
    let w = Window::around(env.core.clone(), tempfile::tempdir().unwrap());
    // The window names the site; an address of its own is not looked at.
    let named = json!({"site": "chatgpt", "address": "https://evil.example/"});
    // The list may be taken in a moment after the pong.
    for tries in 0.. {
        if w.call("open_site", named.clone()).is_ok() {
            break;
        }
        assert!(tries < 200, "the site never became known");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        opened(&w),
        ("https://chatgpt.com/".to_owned(), "the page".to_owned())
    );
    assert_eq!(w.code("open_site", json!({"site": "evil"})), "invalid");
    assert_eq!(w.fakes.asked(), []);
    tauri::async_runtime::block_on(client.close());
}

/// A tool server on this computer that only says where to sign in.
fn sign_in_service() -> String {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let at = base.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let length = head
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .map_or(0, |(_, v)| v.trim().parse().unwrap());
            let mut body = vec![0; length];
            let _ = stream.read_exact(&mut body);
            let path = head.split(' ').nth(1).unwrap_or("");
            let (status, answer) = match path {
                "/.well-known/oauth-protected-resource/mcp" => (
                    200,
                    json!({"resource": format!("{at}/mcp"), "authorization_servers": [at]}),
                ),
                "/.well-known/oauth-authorization-server" => (
                    200,
                    json!({
                        "issuer": at,
                        "authorization_endpoint": format!("{at}/authorize"),
                        "token_endpoint": format!("{at}/token"),
                        "registration_endpoint": format!("{at}/register"),
                        "code_challenge_methods_supported": ["S256"],
                    }),
                ),
                "/register" => (201, json!({"client_id": "galamay-test"})),
                _ => (404, json!({})),
            };
            let answer = answer.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    base
}

#[test]
fn a_sign_in_goes_to_the_browser_and_never_to_the_window() {
    let w = Window::open();
    let base = sign_in_service();
    w.get(
        "set_mcp_config",
        json!({"config": {"servers": [
            {"name": "docs", "transport": {"kind": "http", "url": format!("{base}/mcp")}}
        ]}}),
    );
    w.get("prepare_sign_in", json!({"name": "docs"}));
    let start =
        json!({"name": "docs", "client_id": null, "client_secret": null, "accept_apart": false});
    assert_eq!(w.get("start_sign_in", start.clone()), Value::Null);
    let (address, name) = opened(&w);
    assert!(
        address
            .trim_matches('"')
            .starts_with(&format!("{base}/authorize?")),
        "{address}"
    );
    assert_eq!(name, "the page");
    let waiting = |w: &Window| {
        let servers = w.get("mcp_servers", json!({}));
        servers[0]["sign_in"]["state"].clone()
    };
    assert_eq!(waiting(&w), "waiting");
    // A browser that cannot be opened leaves no sign-in waiting for it.
    w.get("cancel_sign_in", json!({"name": "docs"}));
    w.get("prepare_sign_in", json!({"name": "docs"}));
    w.fakes.answers().start_fails = true;
    assert_eq!(w.code("start_sign_in", start), "failed");
    assert!(until(|| waiting(&w) != "waiting"));
}

/// Puts at `at` a link to something in the folder `outside`: a junction on
/// Windows, which needs no special right.
fn link_out(at: &std::path::Path, outside: &std::path::Path) {
    #[cfg(windows)]
    {
        // The command line takes no `\\?\` form of a path.
        let plain = |p: &std::path::Path| p.display().to_string().replace(r"\\?\", "");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", &plain(at), &plain(outside)])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(not(windows))]
    {
        let file = outside.join("elsewhere");
        std::fs::write(&file, "not a log").unwrap();
        std::os::unix::fs::symlink(file, at).unwrap();
    }
}

#[test]
fn the_log_of_one_of_the_ais_commands_is_opened_as_text() {
    let mut env = tauri::async_runtime::block_on(Env::new());
    let (client, process) = tauri::async_runtime::block_on(async {
        env.grant(galamay_engine::Access::ReadWrite).await;
        env.core.set_commands(&env.dir(), true).await.unwrap();
        let mut c = env.session().await;
        c.chat_ready(1).await;
        c.user(1, "Run it").await;
        let (program, args) = if cfg!(windows) {
            ("cmd", vec!["/c", "echo ready"])
        } else {
            ("sh", vec!["-c", "echo ready"])
        };
        let call = json!({"id": "r", "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir()
        }});
        c.calls(1, 1, json!([call])).await;
        env.pending_task().await;
        let pending = env.core.approvals().await.unwrap().remove(0);
        let call = &pending.calls[0];
        env.core
            .decide(DecideInput {
                task: pending.task.clone(),
                calls: vec![ShownCall {
                    call_id: call.call_id.clone(),
                    preview: call.preview.to_text(),
                    risk: call.risk,
                    effects: Vec::new(),
                    contents: None,
                }],
                allow: true,
                remember: galamay_engine::Remember::Once,
            })
            .await
            .unwrap();
        c.deliver_next(1).await;
        let process = env.core.processes().await.unwrap().remove(0);
        (c, process)
    });
    let w = Window::around(env.core.clone(), tempfile::tempdir().unwrap());
    let which = json!({"task": process.task, "step": process.step});
    w.get("open_process_log", which);
    let (file, name) = opened(&w);
    assert_eq!(name, "the log");
    let log = std::fs::canonicalize(process.log.unwrap()).unwrap();
    assert_eq!(std::path::Path::new(&file), log);
    // Something else in the log's place is not handed to the text program.
    std::fs::remove_file(&log).unwrap();
    std::fs::create_dir(&log).unwrap();
    let which = json!({"task": process.task, "step": process.step});
    assert_eq!(w.code("open_process_log", which.clone()), "refused");
    // Nor is a link that leads out of the folder of the logs.
    std::fs::remove_dir(&log).unwrap();
    let outside = tempfile::tempdir().unwrap();
    link_out(&log, outside.path());
    assert_eq!(w.code("open_process_log", which), "refused");
    assert_eq!(w.fakes.asked(), []);
    tauri::async_runtime::block_on(client.close());
}

#[test]
fn closing_from_the_window_is_carried_out_on_the_window() {
    let w = Window::open();
    let app = w.view.app_handle();
    commands::answer_close(app.clone(), app.state(), commands::CloseChoice::Hide, false);
    // The first time ever, it is said that Galamay goes on in the tray.
    let said = "Galamay is still running here. Quit it from this icon.";
    assert_eq!(
        w.fakes.take(),
        [
            Asked::Window(WindowAsk::Hide),
            Asked::Notify(said.to_owned())
        ]
    );
}

/// The extension's folder is shown by the system; the window names no path.
#[test]
fn the_extension_folder_of_the_app_is_opened_by_the_system() {
    let source = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("manifest.json"),
        r#"{"version":"1.0.0"}"#,
    )
    .unwrap();
    let data = tempfile::tempdir().unwrap();
    let core = AppCore::new(
        data.path(),
        CoreOptions {
            extension_source: Some(source.path().to_owned()),
            ..fakes::options()
        },
    );
    let w = Window::around(core, data);
    assert!(w.call("open_extension_folder", json!({})).is_err());
    assert!(w.fakes.asked().is_empty());
    tauri::async_runtime::block_on(w.core.start()).unwrap();
    w.get("open_extension_folder", json!({"path": "elsewhere"}));
    let (folder, name) = opened(&w);
    assert_eq!(name, "the folder");
    assert_eq!(
        std::path::PathBuf::from(folder),
        w.core.data_dir().join("browser-extension")
    );
}

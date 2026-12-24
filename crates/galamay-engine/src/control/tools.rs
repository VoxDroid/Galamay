//! The tools of the control server.
//!
//! The list is closed and has no tool that decides, changes or stops
//! anything: see [`TOOLS`]. Text that comes from a web page sits under
//! a key whose name starts with `page_`. Every text goes through secret
//! masking when the user's setting asks for it, as what is typed into the
//! chat does.

use galamay_protocol::wire::{PROTOCOL_VERSION, SiteMode};
use serde_json::{Value, json};

use super::ControlCtx;
use crate::core::{Api, ChatInfo, MAX_CHAT_READ_CHARS, SayOutcome};
use crate::error::EngineError;

#[derive(Clone, Copy)]
enum Tool {
    Status,
    Chats,
    Probe,
    Tasks,
    Task,
    History,
    Processes,
    ProcessOutput,
    Events,
    ChatRead,
    ChatMode,
    ChatSend,
}

/// Every tool the server can list, by name and in the order it lists them.
/// The last one is listed only while the user allows sending.
const TOOLS: [(&str, Tool); 12] = [
    ("galamay_status", Tool::Status),
    ("galamay_chats", Tool::Chats),
    ("galamay_probe", Tool::Probe),
    ("galamay_tasks", Tool::Tasks),
    ("galamay_task", Tool::Task),
    ("galamay_history", Tool::History),
    ("galamay_processes", Tool::Processes),
    ("galamay_process_output", Tool::ProcessOutput),
    ("galamay_events", Tool::Events),
    ("galamay_chat_read", Tool::ChatRead),
    ("galamay_chat_mode", Tool::ChatMode),
    ("galamay_chat_send", Tool::ChatSend),
];

/// Longest result text of one call in `galamay_task`, in characters.
const MAX_RESULT_CHARS: usize = 4_000;
/// Longest text of `galamay_chat_send`, in characters.
pub const MAX_SEND_CHARS: usize = 8_000;

/// What a call came to.
pub(crate) enum Outcome {
    /// No tool has this name.
    Unknown,
    /// The JSON the tool returns.
    Done(Value),
    /// A sentence for the caller: the call could not be done.
    Failed(String),
}

type Res = Result<Value, String>;

fn schema(props: &Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// The tools as `tools/list` shows them.
pub(crate) fn definitions(allow_send: bool) -> Vec<Value> {
    let mut v = vec![
        json!({"name": "galamay_status", "description": "Galamay's versions, whether a browser is paired and connected, the approval mode, and how many tasks, waiting approvals and running processes there are.", "inputSchema": schema(&json!({}), &[])}),
        json!({"name": "galamay_chats", "description": "Every chat tab the extension reported: tab, chat, site, state, whether a task is live in it, and the last probe report with its age. Keys that start with page_ come from the web page.", "inputSchema": schema(&json!({}), &[])}),
        json!({"name": "galamay_probe", "description": "Asks the extension what it finds on a tab's page and returns the report (the same as the app's probe).", "inputSchema": schema(&json!({"tab": {"type": "integer", "description": "The tab number from galamay_chats."}, "trace": {"type": "boolean", "default": false, "description": "Also return the page adapter's recent steps (counts, states and short ids only; never page text)."}}), &["tab"])}),
        json!({"name": "galamay_tasks", "description": "The tasks that are not ended, with their chat, state and what Galamay is doing for them.", "inputSchema": schema(&json!({}), &[])}),
        json!({"name": "galamay_task", "description": "One task's cards and, for finished calls, the result text as it was typed into the chat (each cut to 4,000 characters).", "inputSchema": schema(&json!({"task": {"type": "string"}}), &["task"])}),
        json!({"name": "galamay_history", "description": "The newest journal entries, as the app's History shows them. No file contents.", "inputSchema": schema(&json!({"limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 20}}), &[])}),
        json!({"name": "galamay_processes", "description": "The AI's commands that run or ran in the background.", "inputSchema": schema(&json!({}), &[])}),
        json!({"name": "galamay_process_output", "description": "The last lines of a process's output.", "inputSchema": schema(&json!({"id": {"type": "string", "description": "Such as p1."}, "lines": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50}}), &["id"])}),
        json!({"name": "galamay_events", "description": "The last 500 notable events (task and activity changes, deliveries, pauses, link changes, probes, refused messages, approvals asked and answered), oldest first. Pass the newest seq you saw as `after` to read only what is new.", "inputSchema": schema(&json!({"after": {"type": "integer", "minimum": 0}, "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50}}), &[])}),
        json!({"name": "galamay_chat_read", "description": "The last message the user sent and the last finished AI reply that Galamay received for a tab, as page_user_text and page_assistant_text. Nothing is read from the page now.", "inputSchema": schema(&json!({"tab": {"type": "integer"}}), &["tab"])}),
        json!({"name": "galamay_chat_mode", "description": "Asks a chat on a site with two modes (Gemini: chat or task) to switch to `chat` or `task`. It presses the site's own mode switch and nothing else, and reads the mode again afterwards. Refused while the AI is writing or a task works in that chat. Unless the user allowed it for every chat, only an empty new chat is switched; the page says plainly when there is no switch to press. This changes the site's page, never a setting of Galamay's.", "inputSchema": schema(&json!({"tab": {"type": "integer"}, "mode": {"type": "string", "enum": ["chat", "task"]}}), &["tab", "mode"])}),
    ];
    if allow_send {
        v.push(json!({"name": "galamay_chat_send", "description": "Types a message into a chat and sends it as the user's own message. Refused while the AI is writing, while a task works in that chat, for an unknown tab, and more than once per tab every 10 seconds or 30 times an hour in all tabs together. With `mode`, the chat is first switched as galamay_chat_mode does, and nothing is sent if that fails. If the site took the message but its tab is in the background, the answer has waiting: tab_hidden: the message is in the chat and is not sent again.", "inputSchema": schema(&json!({"tab": {"type": "integer"}, "text": {"type": "string", "minLength": 1, "maxLength": MAX_SEND_CHARS}, "mode": {"type": "string", "enum": ["chat", "task"]}}), &["tab", "text"])}));
    }
    v
}

pub(crate) async fn call(ctx: &ControlCtx, name: &str, args: &Value) -> Outcome {
    let Some(&(_, tool)) = TOOLS.iter().find(|(known, _)| *known == name) else {
        return Outcome::Unknown;
    };
    let r = match tool {
        Tool::Status => status(ctx).await,
        Tool::Chats => chats(ctx).await,
        Tool::Probe => probe(ctx, args).await,
        Tool::Tasks => tasks(ctx).await,
        Tool::Task => task(ctx, args).await,
        Tool::History => history(ctx, args).await,
        Tool::Processes => processes(ctx).await,
        Tool::ProcessOutput => process_output(ctx, args).await,
        Tool::Events => events(ctx, args),
        Tool::ChatRead => chat_read(ctx, args).await,
        Tool::ChatMode => chat_mode(ctx, args).await,
        Tool::ChatSend => chat_send(ctx, args).await,
    };
    match r {
        Ok(v) => Outcome::Done(v),
        Err(why) => Outcome::Failed(why),
    }
}

// ---- helpers -----------------------------------------------------------------

fn sentence(e: &EngineError) -> String {
    let s = e.to_string();
    let mut c = s.chars();
    let mut out: String = c
        .next()
        .map(|f| f.to_uppercase().collect())
        .unwrap_or_default();
    out.push_str(c.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// Masks a text when the user's setting asks for it.
fn m(ctx: &ControlCtx, text: &str) -> String {
    if ctx.masking() {
        crate::mask::mask(text).0
    } else {
        text.to_owned()
    }
}

fn mo(ctx: &ControlCtx, text: Option<&str>) -> Value {
    text.map_or(Value::Null, |t| Value::String(m(ctx, t)))
}

fn cut(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}\n(… {} more characters were left out.)", total - max)
}

fn int(args: &Value, key: &str) -> Result<Option<i64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("`{key}` must be a whole number.")),
    }
}

/// An optional true or false argument; absent or null is false.
fn flag(args: &Value, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("`{key}` must be true or false.")),
    }
}

fn need_int(args: &Value, key: &str) -> Result<i64, String> {
    int(args, key)?.ok_or_else(|| format!("`{key}` is needed."))
}

fn ranged(args: &Value, key: &str, lo: i64, hi: i64, default: i64) -> Result<usize, String> {
    let v = int(args, key)?.unwrap_or(default);
    if !(lo..=hi).contains(&v) {
        return Err(format!("`{key}` must be from {lo} to {hi}."));
    }
    Ok(usize::try_from(v).unwrap_or(0))
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` is needed, as text."))
}

fn label(ctx: &ControlCtx, c: &galamay_protocol::wire::ChatLabel) -> Value {
    json!({
        "chat": c.chat,
        "site": c.site,
        "site_name": c.site_name,
        "page_title": mo(ctx, c.title.as_deref()),
    })
}

fn now_ms() -> i64 {
    crate::taskstore::now_ms()
}

/// Runs `work` away from the async threads.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "The engine stopped.".to_owned())
}

fn probe_json(r: &crate::probe::ProbeReport) -> Value {
    let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
    v.as_object_mut().into_iter().for_each(|o| {
        o.insert("age_ms".into(), json!((now_ms() - r.at_ms).max(0)));
    });
    v
}

// ---- tools -------------------------------------------------------------------

async fn status(ctx: &ControlCtx) -> Res {
    let st = ctx
        .ask(|reply| Api::Status { reply })
        .await
        .map_err(|e| sentence(&e))?;
    let live = ctx
        .ask(|reply| Api::LiveTasks { reply })
        .await
        .map_err(|e| sentence(&e))?;
    let approvals = ctx
        .ask(|reply| Api::Approvals { reply })
        .await
        .map_err(|e| sentence(&e))?;
    let p = ctx.procs.clone();
    let running =
        tokio::task::spawn_blocking(move || p.list().iter().filter(|x| x.running).count())
            .await
            .unwrap_or(0);
    Ok(json!({
        "engine_version": env!("CARGO_PKG_VERSION"),
        "app_version": ctx.shared.app_version,
        "wire_version": PROTOCOL_VERSION,
        "paired": st.paired_origin.is_some(),
        "connected": st.connected,
        "extension_version": st.ext_version,
        "approval_mode": st.mode.as_str(),
        "live_tasks": live.len(),
        "pending_approvals": approvals.iter().map(|a| a.calls.len()).sum::<usize>(),
        "running_processes": running,
    }))
}

async fn all_chats(ctx: &ControlCtx) -> Result<Vec<ChatInfo>, String> {
    ctx.ask(|reply| Api::Chats { reply })
        .await
        .map_err(|e| sentence(&e))
}

async fn chats(ctx: &ControlCtx) -> Res {
    let list = all_chats(ctx).await?;
    let out: Vec<Value> = list
        .iter()
        .map(|c| {
            json!({
                "tab": c.tab,
                "chat": c.chat,
                "site": c.site,
                "site_name": c.site_name,
                "page_title": mo(ctx, c.title.as_deref()),
                "state": super::snake(&c.state),
                "present": c.present,
                "tab_hidden": c.hidden,
                "site_mode": c.mode.map(SiteMode::as_str),
                "task_live": c.task.is_some(),
                "task": c.task,
                "probe": ctx.shared.last_probe(c.tab).map(|r| probe_json(&r)),
            })
        })
        .collect();
    Ok(json!({ "chats": out }))
}

async fn probe(ctx: &ControlCtx, args: &Value) -> Res {
    let tab = need_int(args, "tab")?;
    let trace = flag(args, "trace")?;
    let answer = ctx
        .ask(|reply| Api::ProbeChat { tab, trace, reply })
        .await
        .map_err(|e| sentence(&e))?
        .map_err(|e| sentence(&e))?;
    let mut out = probe_json(&answer.report);
    if trace {
        // Only the result holds the trace; the event log has the one-line
        // summary of the probe and nothing more.
        let entries: Vec<Value> = answer
            .trace
            .iter()
            .map(|e| json!({"at": e.at, "text": e.text}))
            .collect();
        out.as_object_mut().into_iter().for_each(|o| {
            o.insert("trace".into(), Value::Array(entries.clone()));
        });
    }
    Ok(out)
}

async fn tasks(ctx: &ControlCtx) -> Res {
    let live = ctx
        .ask(|reply| Api::LiveTasks { reply })
        .await
        .map_err(|e| sentence(&e))?;
    let records = ctx.shared.task_store().all();
    let out: Vec<Value> = live
        .iter()
        .map(|t| {
            let rec = records.iter().find(|r| r.task == t.task);
            json!({
                "task": t.task,
                "tab": t.tab,
                "chat": label(ctx, &t.chat),
                "state": super::snake(&t.state),
                "reason": mo(ctx, t.reason.as_deref()),
                "activity": {"kind": super::snake(&t.activity.kind), "text": m(ctx, &t.activity.text)},
                "steps": t.steps,
                "started_at": rec.map(|r| r.started_at),
                "updated_at": rec.map(|r| r.at),
            })
        })
        .collect();
    Ok(json!({ "tasks": out }))
}

async fn task(ctx: &ControlCtx, args: &Value) -> Res {
    let id = text_arg(args, "task")?.to_owned();
    let (cards, typed) = ctx
        .ask(|reply| Api::TaskResults { task: id, reply })
        .await
        .map_err(|e| sentence(&e))?
        .map_err(|e| sentence(&e))?;
    let out: Vec<Value> = cards
        .iter()
        .map(|c| {
            let result = typed
                .iter()
                .rev()
                .find(|(card, _)| *card == c.id)
                .map(|(_, text)| cut(text, MAX_RESULT_CHARS));
            json!({
                "id": c.id,
                "call_id": c.call_id,
                "tool": c.tool,
                "summary": m(ctx, &c.summary),
                "status": super::snake(&c.status),
                "started_at": c.started_at,
                "ends_at": c.ends_at,
                "progress": c.progress.as_ref().map(|p| json!({
                    "done": p.done,
                    "total": p.total,
                    "message": mo(ctx, p.message.as_deref()),
                })),
                "detail": mo(ctx, c.detail.as_ref().and_then(|d| d.text.as_deref())),
                "result": result,
            })
        })
        .collect();
    Ok(json!({ "cards": out }))
}

async fn history(ctx: &ControlCtx, args: &Value) -> Res {
    let limit = ranged(args, "limit", 1, 100, 20)?;
    let most = u32::try_from(limit).unwrap_or(100);
    let node = ctx.node.clone();
    let rows = blocking(move || {
        node.data_dir().and_then(|dir| {
            galamay_node::fault::at("control.journal", std::path::Path::new(&dir))
                .map_err(|e| galamay_node::NodeError::Database(e.to_string()))
                .and_then(|()| node.newest_steps(most))
        })
    })
    .await
    .and_then(|rows| rows.map_err(|e| sentence(&EngineError::Node(e))))?;
    let out: Vec<Value> = rows
        .iter()
        .map(|(task, e)| {
            json!({
                "task": task,
                "step": e.step,
                "tool": e.tool,
                "status": super::snake(&e.status),
                "summary": m(ctx, &e.summary),
                "paths": e.paths.iter().map(|p| m(ctx, p)).collect::<Vec<_>>(),
                "note": mo(ctx, e.note.as_deref()),
                "allowed_by": e.allowed_by,
                "chat": e.chat.as_ref().map(|c| label(ctx, c)),
                "created_at": e.created_at,
                "updated_at": e.updated_at,
            })
        })
        .collect();
    Ok(json!({ "entries": out }))
}

async fn processes(ctx: &ControlCtx) -> Res {
    let p = ctx.procs.clone();
    blocking(move || p.list())
        .await
        .map(|list| listed_processes(ctx, &list))
}

fn listed_processes(ctx: &ControlCtx, list: &[crate::procs::ProcessInfo]) -> Value {
    let out: Vec<Value> = list
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "tab": p.tab,
                "task": p.task,
                "command": m(ctx, &p.line),
                "cwd": m(ctx, &p.cwd),
                "background": p.background,
                "running": p.running,
                "state": m(ctx, &p.state),
                "exit_code": p.exit_code,
                "started_at": p.started_at,
                "running_ms": p.running_ms,
                "last_output_ms_ago": p.last_output_ms_ago,
                "limit_left_ms": p.limit_left_ms,
                "stopped_by": p.stopped_by,
                "output_lines": p.output_lines,
                "earlier_run": p.earlier,
            })
        })
        .collect();
    json!({ "processes": out })
}

async fn process_output(ctx: &ControlCtx, args: &Value) -> Res {
    let id = text_arg(args, "id")?.to_owned();
    let lines = ranged(args, "lines", 1, 200, 50)? as u64;
    let p = ctx.procs.clone();
    let page = blocking(move || {
        let total = p.output(&id, 1, 1)?.total;
        let from = total.saturating_sub(lines) + 1;
        p.output(&id, from, lines)
    })
    .await
    .and_then(|page| page.map_err(|e| sentence(&EngineError::Refused(e))))?;
    Ok(json!({
        "from": page.from,
        "to": page.to,
        "total": page.total,
        "gap": page.gap,
        "lines": page.lines.iter().map(|l| m(ctx, l)).collect::<Vec<_>>(),
    }))
}

fn events(ctx: &ControlCtx, args: &Value) -> Res {
    let after = match int(args, "after")? {
        Some(a) if a < 0 => return Err("`after` must be 0 or more.".into()),
        Some(a) => Some(u64::try_from(a).unwrap_or(0)),
        None => None,
    };
    let limit = ranged(args, "limit", 1, 200, 50)?;
    let (list, newest) = ctx.shared.notes(after, limit);
    let out: Vec<Value> = list
        .iter()
        .map(|e| {
            let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
            v.as_object_mut().into_iter().for_each(|o| {
                o.insert("text".into(), Value::String(m(ctx, &e.text)));
            });
            v
        })
        .collect();
    Ok(json!({ "events": out, "newest_seq": newest }))
}

async fn find_chat(ctx: &ControlCtx, tab: i64) -> Result<ChatInfo, String> {
    all_chats(ctx)
        .await?
        .into_iter()
        .find(|c| c.tab == tab)
        .ok_or_else(|| sentence(&EngineError::UnknownTab(tab)))
}

async fn chat_read(ctx: &ControlCtx, args: &Value) -> Res {
    let tab = need_int(args, "tab")?;
    let c = find_chat(ctx, tab).await?;
    let mut masked = 0usize;
    let mut one = |text: &str| -> String {
        let text: String = text.chars().take(MAX_CHAT_READ_CHARS).collect();
        if ctx.masking() {
            let (t, n) = crate::mask::mask(&text);
            masked += n;
            t
        } else {
            text
        }
    };
    let user = c.last_user.as_ref().map(|(t, at)| (one(t), *at));
    let assistant = c.last_assistant.as_ref().map(|(t, at)| (one(t), *at));
    Ok(json!({
        "tab": c.tab,
        "page_title": mo(ctx, c.title.as_deref()),
        "page_user_text": user.as_ref().map(|u| &u.0),
        "page_user_at": user.as_ref().map(|u| u.1),
        "page_assistant_text": assistant.as_ref().map(|a| &a.0),
        "page_assistant_at": assistant.as_ref().map(|a| a.1),
        "masked_values": masked,
    }))
}

/// The `mode` argument of a tool: `chat` or `task`, or none.
fn mode_arg(args: &Value) -> Result<Option<SiteMode>, String> {
    match args.get("mode") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_str() {
            Some("chat") => Ok(Some(SiteMode::Chat)),
            Some("task") => Ok(Some(SiteMode::Task)),
            _ => Err("`mode` must be `chat` or `task`.".into()),
        },
    }
}

/// Asks the page of `tab` to switch to `mode` and waits for its answer. The
/// user's setting only says whether a chat that already holds messages may
/// be switched; the page presses the site's own switch and nothing else.
async fn switch_mode(ctx: &ControlCtx, tab: i64, mode: SiteMode) -> Result<SiteMode, String> {
    let any_chat = ctx.allow_mode_switch();
    ctx.ask(|reply| Api::SetPageMode {
        tab,
        mode,
        any_chat,
        reply,
    })
    .await
    .map_err(|e| sentence(&e))?
    .map_err(|e| sentence(&e))
}

async fn chat_mode(ctx: &ControlCtx, args: &Value) -> Res {
    let tab = need_int(args, "tab")?;
    let Some(mode) = mode_arg(args)? else {
        return Err("`mode` is needed: `chat` or `task`.".into());
    };
    find_chat(ctx, tab).await?;
    let now = switch_mode(ctx, tab, mode).await?;
    Ok(json!({ "tab": tab, "mode": now.as_str() }))
}

async fn chat_send(ctx: &ControlCtx, args: &Value) -> Res {
    if !ctx.allow_send() {
        return Err("Sending is off. The user can allow it in the Galamay app.".into());
    }
    let tab = need_int(args, "tab")?;
    let text = text_arg(args, "text")?;
    let mode = mode_arg(args)?;
    let chars = text.chars().count();
    if chars == 0 || chars > MAX_SEND_CHARS {
        return Err(format!(
            "`text` must be from 1 to {MAX_SEND_CHARS} characters."
        ));
    }
    let chat = find_chat(ctx, tab).await?;
    // The switch comes first, and a message is sent only into a chat that
    // is in the mode that was asked for.
    if let Some(mode) = mode {
        switch_mode(ctx, tab, mode).await?;
    }
    let reserved = ctx.reserve_send(tab).map_err(|wait| {
        format!("Too many sends: wait {wait} seconds before sending again. At most one message per tab every 10 seconds, and 30 an hour in all tabs together, are sent.")
    })?;
    let text_owned = text.to_owned();
    let sent = ctx
        .ask(|reply| Api::Say {
            tab,
            text: text_owned,
            chat: None,
            by_user: false,
            reply,
        })
        .await;
    let sent = match sent {
        Ok(r) => r,
        Err(e) => {
            ctx.release_send(reserved);
            return Err(sentence(&e));
        }
    };
    let outcome = match sent {
        Ok(o) => o,
        // It may have been typed: the place stays taken.
        Err(e @ EngineError::NoAnswer(_)) => return Err(sentence(&e)),
        Err(e) => {
            ctx.release_send(reserved);
            return Err(sentence(&e));
        }
    };
    // The journal keeps it under the task live in that chat, or under
    // `control`.
    let task = chat.task.clone().unwrap_or_else(|| "control".to_owned());
    let node = ctx.node.clone();
    let _ = tokio::task::spawn_blocking(move || {
        node.record_note(&task, "control.say", "Sent by a control client")
    })
    .await;
    Ok(match outcome {
        SayOutcome::Sent => json!({ "sent": true, "tab": tab, "characters": chars }),
        SayOutcome::TabHidden => json!({
            "sent": true,
            "waiting": "tab_hidden",
            "tab": tab,
            "characters": chars,
            "note": "The message is in the chat. The chat's tab is in the background, so the site has not shown it yet. It is not sent again; when the user opens the tab, the site goes on.",
        }),
    })
}

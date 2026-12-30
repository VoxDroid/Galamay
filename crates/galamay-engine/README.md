# galamay-engine

The desktop engine of Galamay. It runs the local link server that the browser
extension connects to (`docs/protocol.md` section 2), the harness loop that
turns the AI's replies into tool calls and results (sections 4, 5 and 9), and
the node that runs file tools under the scope rules and keeps the journal
(`galamay-node`, sections 6 to 8), and the processes the AI
starts with `proc.run` (section 6, "Commands").

The crate has two faces:

- a Rust API, `Engine`, for the desktop app;
- `galamayd`, a binary that exposes the part of it listed under "Commands"
  below as newline-delimited JSON on stdin and stdout. The rest, such as the
  web, safety and access settings, is for the desktop app.

## Rust API

```rust
let cfg = EngineConfig::new(data_dir);       // ports 47615..=47624, system clock
let engine = Engine::start(cfg).await?;      // opens the node (runs its recovery), binds 127.0.0.1
let report = engine.recovery();              // what the node's recovery found at start
let warnings = engine.start_warnings();      // warnings from the start
let code = engine.start_pairing()?;          // six digits, 120 seconds, one use
let mut events = engine.subscribe();         // EngineEvent stream
engine.add_scope("C:/Users/me/Downloads", Access::ReadWrite).await?;
// `preview` is the token of the approval the user saw (CallPreview::preview).
engine.decide(&task, vec![DecidedCall { call_id: "c1".into(), preview }], true, Remember::Once).await?;
engine.undo(&task, None).await?;
engine.stop().await;                         // releases the data folder
```

| Method | What it does |
| --- | --- |
| `Engine::start(EngineConfig)` | Opens the node on the data folder, loads the pairing record, binds `127.0.0.1` and serves. |
| `port()` | The port the link listens on. |
| `path_style()` | `PathStyle::Windows` or `PathStyle::Posix`: how this system writes paths, the value the engine sends in `welcome.path_style`. For display only. Also in `status()`. |
| `recovery()` | What the node's recovery found at start. |
| `start_warnings()` | Warnings from the start: a damaged pairing record, a pairing record from an earlier version (the extension must pair again), a damaged task record, lines of the record of handled replies that could not be read, or that record not readable or writable at all (then no reply from the AI is acted on in this run). |
| `subscribe()` | A new receiver of `EngineEvent`s. Events emitted before the call are not delivered. |
| `status()` | Port, whether the extension is connected (and its version), the paired origin, whether a code is active, the lock after wrong codes, the details of the pairing, the number of open tasks, the path style, the approval mode, the access level of new chats and how many chats are in plan mode. |
| `mode()` / `set_mode(mode)` | The approval mode (`ApprovalMode`: `Manual`, `AcceptEdits`, `Auto`, `Bypass`; `docs/protocol.md` section 7, "Approval modes") / sets it, returning the mode in force. The app may set any mode. A raise applies at once to calls waiting for approval; a lowering takes back what the mode decided in batches that have not started running and offers those calls again (the user's own decisions stay). Every mode is kept across a restart, `bypass` too, and a change by the extension never raises the mode a restart starts in. A raise that cannot be saved is refused (`EngineError::Refused`); a lowering is set anyway, with a warning. Emits `ModeChanged` and sends `mode` to the extension when the mode changes. |
| `would_run_without_asking(mode)` | How many calls waiting for approval now a raise to `mode` would let run, counted with the same rule the raise uses; 0 at or below the mode in force. Changes nothing; the count can be out of date by the time the user confirms, and the raise decides from what it finds then. |
| `start_pairing()` / `cancel_pairing()` | Opens a new code (voiding any earlier one) / voids it. |
| `unpair()` | Forgets the paired extension and closes every connection. |
| `scopes()`, `add_scope(path, access)`, `remove_scope(path)` | Granted folders. A change sends the instruction block again to every chat tab. A folder that would make the block longer than 100,000 characters is not granted (`EngineError::Refused`; earlier grants are unchanged). `remove_scope` returns whether anything was granted there. |
| `scope_removal(path)` | What removing that grant would change, for the user to confirm first; changes nothing. A `ScopeRemoval`: `changes`, each `removed` (`listed`, `access`, `folder` when found, `after`: `none`, `read`/`read_write` with `through`, or `unknown` with `why`) or `relisted` (`listed`, `now`, `access`), and a plain `message`. Warns when removing a read-only grant inside a read and write one makes the folder writable (`docs/protocol.md` section 7 item 2). |
| `remove_scope_report(path)` | Removes like `remove_scope` and returns a `ScopeRemoval` saying what is true now, read from the grants as the removal left them. |
| `tasks()` | `TaskSummary` for every task, newest first: id, goal, latest state and reason, tab, start and update times (milliseconds), and the journal's `TaskInfo` when the journal has the task (its `undoable` counts the done steps undo can reverse), and `todo { done, total }` when the AI wrote a task list. Goal and state come from the task record and survive a restart. |
| `task_todo(task)` | The AI's task list as that task last wrote it, or `None` (`docs/protocol.md` section 6, "Task list"). |
| `journal(task)` | The task's journal entries; each says who let it run in `allowed_by` (`user`, `user_for_task`, `remembered`, or `mode` with the mode; absent for rows from before this was recorded). |
| `live_tasks()` | Tasks that are not ended, with state, goal and step count. |
| `pending_approvals()` | Calls waiting for a decision, per task; each `CallPreview` carries its `preview` token and, for a folder, its `contents`. |
| `decide(task, calls, allow, remember)` | Approves or denies calls, exactly like the extension's `decision`. `calls` are `DecidedCall { call_id, preview }`; a preview that is not the one of the call now waiting gives `EngineError::PreviewMismatch` and decides nothing; a call decided already (here or in the extension) gives `EngineError::Refused` and decides nothing. When calls are left undecided, the extension gets an `approval` with only those calls and `ApprovalPending` is emitted with the same calls; the same happens after a `decision` from the extension. |
| `stop_task(task)` | Like the extension's stop button. The stop holds: no reply in that conversation starts a task until there is a new request there (`docs/protocol.md` section 9, "Stop"). |
| `undo(task, step)` | Undoes a task or one step; an open task is stopped first. |
| `listed_scope(path)` | The grant the folder at `path` has of its own, however the path is spelled; changes nothing |
| `set_commands(path, on)` | Turns commands on or off for a granted read and write folder (`docs/protocol.md` section 6, "Commands"); sends the instruction block again. Processes already running go on. |
| `set_scope_write(path, on)` | Makes a granted folder read and write with commands on or off in one step, so that no other level is ever in force in between; sends the instruction block again. A change that would make the block longer than its limit is taken back, as for a grant. |
| `processes()` | `ProcessInfo` for each of the AI's processes: this run's, running first, then commands earlier runs left open (`earlier: true`, from the journal, for example "left running when Galamay quit; Galamay can no longer stop it", with `pid` and `log`). |
| `process_output(id, from, max)` | Up to `max` (at most 2,000) lines of a process's output from line `from`, as an `OutputPage`; `gap` says when older lines were removed. |
| `stop_process(id)`, `more_time(id, secs)`, `to_background(id)`, `set_process_limit(id, secs)` | Stop a process and all it started; give a command waiting in the foreground more time; move it to the background now (its result goes to the AI with status `running`); set or remove a time limit counted from its start. |
| `process_settings()` / `set_process_settings(s)` | `ProcessSettings`: `on_quit` (`stop`, default, or `leave_running`, which applies to background processes started after the change), `local_time` (`while_commands_on`, default, or `off`), `log_retention` (`seven_days`, default, or `forever`) and `max_wait_secs` (60 to 3,600, default 600). Kept in `process-settings.json`. |
| `clear_process_logs()` | "Clear now": deletes the logs of every process not running; returns how many files. |
| `mcp_config()` / `set_mcp_config(c)` | The connected MCP servers (`docs/protocol.md` section 6, "Connected servers"): `McpConfig { servers: [ServerConfig { name, enabled, transport, tools, call_secs, rule }] }` (at most 16), where `rule` is `ask`, `allow` or `block`, `transport` is `{"kind":"stdio","program","args","cwd","env"}`, `{"kind":"http","url","headers"}` or `{"kind":"websocket","url","headers"}`, and `tools` maps a tool's name to `{enabled, allow}`. Kept in `mcp-servers.json`; headers and environment may hold tokens. Setting it checks every rule, saves, and connects again the servers whose connection settings changed. For the desktop app only. |
| `mcp_servers()` | `ServerStatus` of each server: `state` (`off`, `connecting`, `ready`, `failed`, `blocked` by its rule, or `sign_in` when the server asks for one), `enabled`, `rule`, `error`, `sign_in` (a `SignInView`: never a token), the name and version the server gives, its tools (`name`, `call_name`, `description`, `signature`, `enabled`, `allow`, `read_only`, `destructive`) and the tools left out with why. `EngineEvent::ServersChanged` says when to read it again. |
| `reconnect_mcp_server(name)` | Connects a server again ("Try again"). |
| `prepare_sign_in(name)`, `start_sign_in(name, client_id, client_secret, accept_apart)`, `cancel_sign_in(name)`, `sign_out_server(name)` | OAuth sign-in to a server at an address (`docs/protocol.md` section 6, "Connected servers"). `prepare_sign_in` returns a `SignInPlan` to show the user; a plan with hosts in `apart` starts only with `accept_apart`; `start_sign_in` returns the address to open in the browser and must not be shown to the window. For the desktop app only; `galamayd` has no command for these. |
| `attachment_settings()` / `set_attachment_settings(s)` | `AttachmentSettings`: `long_results_as_file` (default false) and `ai_attachments` (default true). Kept in `attachment-settings.json`; the extension is told in a `settings` message. `long_results_as_file` turns a result of more than 3,000 characters into an attached text file with a short summary in the message (and the full text again if the site cannot take the file); `ai_attachments` also covers the images and files the AI itself attaches with `fs.read` and `fs.attach`. |
| `safety_settings()` / `set_safety_settings(s)` | `SafetySettings`: `mask_secrets` (default true) and `notes_in_new_chats` (default true: the notes of the granted folders go once, in the `notes` of `instructions`, with the first block of a new chat). Kept in `safety-settings.json`. |
| `stop()` | Stops the AI's processes, or leaves background ones running as `on_quit` says; closes the listener and every connection, lets a running call finish, releases the node. |

`EngineConfig` holds the data folder, the port (`None` scans 47615 to 47624,
`Some(p)` uses `p`, `Some(0)` lets the system choose), the clock (`SystemClock`
or `ManualClock` for tests), the real-time tick on which deadlines are checked,
the `Limits`, the node's options, the version reported in `welcome` and
`first_mode`, the approval mode of a data folder never used before. Of the
node's options, `commands_with_write` (off by default, set by the desktop app)
turns commands on in each new read and write grant.

**Start events.** Node recovery and start warnings happen inside
`Engine::start`, before anyone can call `subscribe()`, so they never arrive as
`EngineEvent::Recovered` or `EngineEvent::Warning` on a receiver. Read them
with `recovery()` and `start_warnings()` after the start. (`galamayd` prints
them as `recovered` and `warning` lines right after `listening`.)

**Types.** The crate re-exports the node and wire types its public signatures
use, so the desktop app needs no direct dependency on `galamay-node` or
`galamay-protocol`: `Access`, `Checkpoint`, `CheckpointHook`, `JournalEntry`,
`NodeError`, `NodeOptions`, `RecoveredStep`, `RecoveryReport`, `Scope`,
`StepStatus`, `TaskInfo`, `UndoFailure`, `UndoReport`, the node's
`FolderContents` as `NodeFolderContents`, and `Bytes32`, `CallPreview`,
`Card`, `CardDetail`, `CardStatus`, `DecidedCall`, `DetailKind`, `Effect`,
`EffectOp`, `FolderContents`, `PathStyle`, `Remember`, `Risk`, `TabId`,
`TaskState`, `ApprovalMode`.

**Files in the data folder.** `pairing.json` (`"version": 3`, for wire
version 3) holds the paired origin and the link key `K` that pairing derived
(`docs/protocol.md` section 2). Anyone who reads it can act as either side of
the link. A record of `version` 1 or 2 is treated as no pairing, with a start
warning to pair again.
`engine-tasks.jsonl` is the task record: one line per
change of a task's state, compacted at start, and during a run once it holds
more than 2000 tasks, to the latest line of the 1000 most recently changed
tasks. A task that was open when the engine last stopped is recorded as
`stopped` after an orderly stop and as `failed` after a crash.
`engine-calls.jsonl` (`CALLS_FILE`) is the record of handled replies and
accepted calls that keeps a reply from acting twice, even after a restart:
one line per reply (`chat`, `turn`, SHA-256 of the text, `complete`) and per
call (`chat`, `turn`, call id), synced to disk before the reply is acted on,
compacted at start, and during a run once it grew by more than
100,000 lines, to the newest 100,000 keys (`MAX_KEPT_CALLS`). A write that
fails part way is cut back off, so the file stays as it was; if that fails
too, nothing more is written and no further reply is acted on in that run.
`engine-mode.json` (`MODE_FILE`) holds the approval mode the engine starts
in: `{"version": 1, "mode": "auto"}`, written to a temporary file of a name
no other write uses and renamed, and read through one handle with a bounded
read. A change by the extension is kept as the lower of its mode and the
record already kept. A missing record starts the engine in `manual`; an
unusable one (unreadable, not a file, too large, damaged or another version)
does too, with a start warning, until a mode is chosen in the app, which
rewrites it. Only a data folder never used (no `journal.db` in it) takes
`EngineConfig::first_mode` instead, written to the record at once: `Manual`
by default and in `galamayd`, `Bypass` from the desktop app.

## galamayd

```
galamayd --data <folder> [--port <port>] [--full-home-paths]
```

Without `--port` it tries 47615 to 47624. Bad arguments exit with code 2; a
failure to start prints `{"event":"fatal","message":"..."}` and exits with
code 1. On end of input or after `shutdown` it stops the engine, prints
`{"event":"stopped"}` and exits with code 0.

### Output

Every line on stdout is one JSON object with an `event` field. At start:

```json
{"event":"listening","port":47615}
```

followed by `{"event":"recovered","report":{...}}` when the node's recovery
found interrupted steps, and `{"event":"warning","message":"..."}` for start
warnings.

Then the engine's events, as they happen:

| `event` | Fields |
| --- | --- |
| `connection` | `connected`, `ext_version` (when connected) |
| `pairing_opened` | `expires_in_secs` |
| `pairing_closed` | `reason`, `cause`: `paired`, `unfinished`, `attempts`, `expired`, `replaced`, `cancelled`, `locked` or `error`; once per code, when it ends (`docs/protocol.md` section 2, "Attempts" and "Pending pairing") |
| `pairing_locked` | `remaining_secs`; several wrong codes locked pairing (`docs/protocol.md` section 2, "Lock after several wrong codes") |
| `pairing_unlocked` | the user ended the lock |
| `paired` | `origin`; only once the session exchange confirmed the new key and it is stored, right before `pairing_closed` with cause `paired` |
| `unpaired` | |
| `task` | `task`, `tab`, `state`, `reason` (when there is one), `goal`, `chat` |
| `activity` | what Galamay does for a task now (`docs/protocol.md` section 3, `task_state.activity`) |
| `cards` | `task`, `tab`, `cards` (section 3 `Card`s) |
| `approval_pending` | `task`, `tab`, `calls` (section 3 `CallPreview`s still undecided); sent again after each decision, from either side, that leaves calls undecided, and replaces the one before |
| `approval_closed` | `task` |
| `undo_report` | `task`, `restored`, `failed` |
| `reply_ignored` | `tab`, `turn`, `reason` |
| `reply_too_large` | `tab`, `turn`, `chars`, `limit` (UTF-16 code units; the reply was not read, the AI was told, and it counts as a format error) |
| `mode_changed` | `mode`, `previous`, `by`: `app` or `extension` (the extension can only lower it) |
| `process_started`, `process_changed` | `info`: a `ProcessInfo` (id, chat, tab, task, step, card id, program, args, line, folder, background, running, state, exit code, start, run time, last output, time left, who stopped it, lines and bytes, log, pid, detached, and `ended`: `ok`, `failed` or `stopped`) |
| `process_output` | `id`, `lines` (lines so far; at most four of these a second; `process_output` reads them) |
| `process_notice` | `id`, `what`: a background process failed (exit code other than 0, a signal, or too much output) |
| `servers_changed`, `chats_changed` | a connected server, or a chat tab or site, changed |
| `probe_report` | the extension's answer to a site check |
| `access_changed`, `default_access_changed` | the access level or plan switch of a chat, or the level of new chats, changed |
| `plan_submitted`, `plan_closed` | the AI sent a plan that waits for the user, or it no longer waits |
| `warning` | `message` |

### Commands

One JSON object per line on stdin, with a `cmd` field. Any command may carry
an `id` (any JSON value); it is copied into the reply. Lines longer than 1 MiB
are refused.

| Command | Fields | Result |
| --- | --- | --- |
| `status` | | `{port, connected, ext_version?, paired_origin?, pairing?, pairing_open, pairing_lock?, open_tasks, path_style, mode, default_access, plans_on}`; `path_style` is `"windows"` or `"posix"`, the value sent in `welcome`; `mode` is the approval mode |
| `mode` | | the approval mode: `"manual"`, `"accept_edits"`, `"auto"` or `"bypass"` |
| `set_mode` | `mode`: one of those four | the mode now in force; fails, and changes nothing, for a raise that cannot be saved |
| `set_commands` | `path`, `on` | the grant (`commands` says whether commands are on) |
| `processes` | | list of `ProcessInfo` |
| `process_output` | `id`, `from` (optional, default 1), `max` (optional, default 500) | an `OutputPage` |
| `stop_process`, `to_background` | `id` | `null` |
| `more_time` | `id`, `secs` | `null` |
| `set_process_limit` | `id`, `secs` (optional; absent removes the limit) | `null` |
| `process_settings` | | the `ProcessSettings` |
| `set_process_settings` | `settings`: a `ProcessSettings` | the settings now in force |
| `clear_process_logs` | | how many files were deleted |
| `mcp_config` | | the `McpConfig` |
| `set_mcp_config` | `config`: an `McpConfig` | `null` |
| `mcp_servers` | | a list of `ServerStatus` |
| `reconnect_mcp_server` | `name` | `null` |
| `roles`, `my_commands`, `prompts` | | the user's roles, own commands and saved prompts |
| `set_roles`, `set_my_commands`, `set_prompts` | `roles`, `commands` or `prompts`: the whole new list | `null`, or an error that says what is wrong with it |
| `set_chat_role` | `chat`, `role` (optional; absent takes the role away) | a sentence for the user when something about it needs saying, else `null` |
| `attachment_settings` | | the `AttachmentSettings` |
| `set_attachment_settings` | `settings`: an `AttachmentSettings` | the settings now in force |
| `would_run_without_asking` | `mode` | how many waiting calls a raise to `mode` would let run; changes nothing |
| `pair` | | answered with `{"event":"pairing_code","code":"123456","expires_in_secs":120}` instead of a reply |
| `cancel_pairing` | | `true` if a code was open (an expired one ends as `expired`) |
| `unlock_pairing` | | `true` if a pairing lock (after several wrong codes) was running and is now ended; the same as the app's "End the lock now". Only this local side can end a lock: no message of the link and no tool of the control server does |
| `unpair` | | `true` if an extension was paired |
| `scopes` | | `[{path, access, added_at}]` |
| `add_scope` | `path`, `access`: `"read"` or `"read_write"` | the new scope |
| `scope_removal` | `path` | what removing that grant would change, as `scope_removal(path)` above; changes nothing |
| `remove_scope` | `path` | what is true after removing it, as `remove_scope_report(path)` above (`changes` is empty when nothing was granted there) |
| `tasks` | | `[{id, goal, state?, reason?, tab?, chat?, started_at, updated_at?, journal?}]`, newest first; times in milliseconds; `journal` is the journal's `{id, created_at, tainted, remembered, steps, done, undone}` |
| `live_tasks` | | `[{task, tab, state, reason?, goal, steps}]` |
| `journal` | `task` | the task's journal entries |
| `undo` | `task`, `step` (optional) | `{task, restored, failed}` |
| `approvals` | | `[{task, tab, calls}]` |
| `decide` | `task`, `calls`: `[{call_id, preview}]` with each call's `preview` from `approval_pending` or `approvals`, `allow`, `remember` (optional, `"once"` or `"task"`, default `"once"`) | `null`; a wrong `preview` fails and decides nothing; the old `call_ids` field is refused |
| `stop_task` | `task` | `null` |
| `shutdown` | | `null`, then the engine stops |

A reply looks like

```json
{"event":"reply","cmd":"undo","ok":true,"result":{"task":"t1","restored":2,"failed":[]},"id":7}
```

or, when the command failed or could not be read,

```json
{"event":"reply","cmd":"undo","ok":false,"error":"there is no task named `t9`","id":7}
```

`cmd` is `null` when the line was not JSON or had no `cmd`. Replies come in
the order of the commands; events are printed as they happen and may come
before or after the reply of the command that caused them.

Example session:

```
> {"cmd":"add_scope","path":"C:/Users/me/Downloads","access":"read_write"}
< {"event":"reply","cmd":"add_scope","ok":true,"result":{"path":"C:/Users/me/Downloads","access":"read_write","added_at":1765180800}}
> {"cmd":"pair"}
< {"event":"pairing_code","code":"123456","expires_in_secs":120}
< {"event":"pairing_opened","expires_in_secs":120}
```

## Behavior worth knowing

Most of these are now written into `docs/protocol.md`; the engine's own
details are noted.

- **Approval modes.** The mode is read when a batch is planned: each call
  that needs approval and that the mode allows (by its preview's `risk` and
  the plan's `tainted`) is decided as allowed, once, before the approval is
  sent, and its card gets `allowed_by_mode` and the detail "Allowed without
  asking: the approval mode is …". Moving a whole folder counts as a delete,
  and in `accept_edits` and `auto` a tainted task's change into an auto-run
  place (a path with a part starting with a dot, build and test
  configuration, scripts and programs; `galamay_node::auto_run_place`) asks. It then runs through the node's usual
  checks for an approved call (previewed request, stamps), so a mode never
  lets anything run that an approval by the user would not. A raise decides,
  in the same way, the waiting calls it allows, then sends the cards and
  either the remaining `approval` or `task_state` `running`. The extension's
  `set_mode` above the mode in force gets `mode_refused`. The mode is the
  first message after `welcome`. A lowering takes back the mode's decisions
  in batches not yet running: `mode`, then `cards` with those calls at
  `needs_approval` without `allowed_by_mode`, then `approval` with them.
  `bypass` counts as `auto` for a program, a chat answering another chat's
  question, and a chat Galamay or a control client wrote into until the user
  writes there. A critical command (`Planned::critical`) is never allowed by
  a mode or a rule.
- **Batch order.** After a change that does not succeed, the changes after
  it are `skipped`, with `skipped_after` on their cards; reads always run.
  A user message before a batch starts running cancels it in every mode.
- **Home folder as `~`.** The instruction block and result bodies write the
  user's home folder as `~`; the content `fs.read` returns is never
  rewritten, and cards, approvals and the journal keep full paths.
  `EngineConfig::home_as_tilde` (default `true`) or `--full-home-paths`
  turns it off.
- **Second connection.** A newer authenticated session replaces the older
  one, which is closed with code 1000 ("replaced by a newer session").
- **Connections.** At most 16 at once. At the limit the oldest idle
  connection (no exchange running, no session) is closed with code 1013; a
  connection in an exchange and the session are never closed to make room.
  If none is idle the newcomer's upgrade is answered and it is closed with
  1013; past 16 such refusals in progress, newcomers are dropped unanswered.
  An exchange must end within 10 seconds of its first message, and a
  connection without a `welcome` lives at most 30 seconds (engine clock). The
  HTTP upgrade must arrive within 10 seconds and fit in 8 KiB.
- **Exchanges.** Before `welcome` only `ping`, `pair`, `pair_share`,
  `pair_confirm`, `hello` and `prove` are read, each only in its place, and
  each connection may run one pairing and one session exchange; anything
  else is answered `error` `bad_message` (`unknown_type` for an unknown
  type, `bad_version` for another version; a frame that is not JSON or is
  over 1 MiB is closed without an answer) naming what was refused, is not acted on, and the connection is then
  closed with code 1008. Pairing is CPace over ristretto255
  (`galamay_protocol::auth`); an attempt is counted when `pair_share` arrives,
  five per code, and fails at a wrong tag, a refused share, a failure of the
  engine's random source (answered `internal`), or when its connection ends
  first; the fifth failure voids the code at once. An exchange counts only
  against the code that was open at its `pair`: a share or tag that comes
  after that code ended gets `pairing_closed` with how it ended and costs a
  newer code nothing. `pair` is
  limited to 10 per second (burst 20) for the whole
  engine; beyond that it gets `busy` and code 1013.
- **Rate.** A connection may send 400 messages in a burst and 200 per second
  on average; beyond that it is closed with code 1008.
- **Pairing.** While an extension is paired, only its origin can open the
  link, so another extension cannot pair until the user unpairs. Pairing
  again from the same origin replaces the link key, but only once the new
  key is confirmed: a right `pair_confirm` makes a pending pairing, held in
  memory for that connection, and a session exchange on the same connection
  within 10 seconds (`PAIRING_PENDING_TTL`) stores it. If the connection ends,
  the proof is wrong, the 10 seconds pass or the engine stops first, the
  pending key is dropped, the code ends as `unfinished`, and the earlier
  pairing stays in force; `status()` shows a pairing only once it is stored.
  When the 10 seconds pass without a `hello`, the connection is closed with
  1008 and nothing is answered; a `prove` that comes after them (its `hello`
  came in time) is answered `pairing_closed` with cause `unfinished`.
- **After `welcome`.** Without being asked, the engine sends a `task_state`
  for every open task and for the 100 most recently changed ended ones (from
  this run, or from the task record of an earlier run, such as tasks a
  crash failed), the cards of each task it holds in memory and the approval
  of each task still waiting (undecided calls only, same previews), then
  `synced` with the number of tasks named. A task the extension holds that
  was not named is gone. Nothing runs again; `chat_ready` sends none of it
  again (`docs/protocol.md` section 3, "After welcome"). All of it takes one
  place in the connection's send queue (`Limits::outbound_queue`), so a
  history larger than the queue still arrives whole.
- **Conversations.** Each tab shows one `chat`. A `chat_ready` with a new
  `chat` ends the tab's open task with `stopped` and cancels its approval. An
  `assistant_done` whose `chat` is not the tab's current one gets `error`
  `bad_message` and is not acted on. A reply is acted on at most once and a
  call runs at most once, across all tabs and across restarts: their keys
  go to `engine-calls.jsonl` before anything happens (see "Files in the data
  folder"), so going back to an earlier conversation, the same chat in two
  tabs, or a reply the extension sends again after a restart does nothing.
  The same reply reported again gets no answer. A different reply that
  reuses a call id of a turn whose calls were accepted (regenerated or
  edited) is not acted on and gets `error` `turn_used` with `re` naming its
  `assistant_done`; the `reply_ignored` event tells the desktop app.
  When the keys cannot be written, the reply is not acted on: it gets
  `error` `internal`, and a `warning` event says why.
- **Tabs.** The engine keeps its tabs across reconnects, so `unknown_tab`
  comes only for a tab not reported with `chat_ready` since the engine
  started (or closed with `chat_closed` since, or forgotten beyond 256 tabs).
- **Card ids** are `<task>:<step>:<call id>`, so ids stay unique across steps.
- **Frame size.** No message to the extension exceeds 1 MiB (`docs/protocol.md`
  section 3, "Frame size"); the bounds are checked at compile time in
  `src/frames.rs`. An approval whose calls do not fit one frame goes out as
  numbered parts (`part`, `parts`); cards go out in as many `cards` messages
  as needed; `undo_report` lists at most 100 failures plus `more_failed`
  (the `undo_report` event on stdout and `Engine::undo` keep the full list).
  A call whose preview is beyond the limits is blocked, not offered. A frame
  over 1 MiB, which the limits rule out, is not sent and shows as a
  `warning` event. Text for the chat (`send_text`, a results message or a
  note) is at most 24,000 characters (section 5); the instruction block is
  at most 100,000, and a grant that would make it longer is refused.
- **Delivery.** A `send_text` that fails (`delivery` `ok: false`, or no
  answer in 30 seconds) is sent again with the same `seq`, at once and then
  after 5, 10, 15 and 20 seconds; the sixth failure pauses the task.
  `chat_busy` is no failure. `page_left_during_send`, `chat_changed` and
  `pasted_as_attachment` are final: nothing is sent again and the task
  pauses at once. `not_recorded` and `not_inserted` (nothing was typed) are
  retried like any other error. When the site takes none of the files the AI
  asked for, the results go without them after the second failure, with a
  line that says so, and the task goes on. The pause reason is plain words
  for these five and quotes any other error as the extension wrote it; the
  user's next message in the chat lets the task go on. The strings of all
  but `chat_changed` are exported as `PAGE_LEFT_DURING_SEND`,
  `PASTED_AS_ATTACHMENT`, `NOT_RECORDED` and `NOT_INSERTED`.
- **Card statuses.** A call not run because an earlier call failed is
  `skipped`. A call not run because its task ended is `failed` with an
  explanation.
- **Calls after a blocked call** are not offered for approval; they are
  skipped. A call blocked when the batch was planned stays `blocked` when it
  runs, even if it would be allowed by then.
- **Answers are final.** A call the user denied is `denied` when the batch
  runs, whatever its verdict then; a call offered for approval runs only
  with its own allow. `remember` `task` is accepted only for calls of risk
  `write`: allowing an `overwrite` or `delete` call with it gets `error`
  `bad_message` (or `EngineError::Refused`) and decides nothing; a denial
  ignores `remember`.
- **Execution.** Calls run one at a time so a stop takes effect between them;
  a call that changes a file an earlier call of the same batch overwrote runs
  together with that call, because the node allows such a file to differ from
  its preview only within one `execute`.
- **Effects** in an approval: `copy` and `move` carry exactly `from` and
  `to`; every other operation carries exactly `path`. An effect with any
  other field is refused when decoded (the one exception to "unknown fields
  are ignored").
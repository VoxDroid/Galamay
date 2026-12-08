# galamay-engine

The desktop engine of Galamay. It runs the local link server that the browser
extension connects to (`docs/protocol.md` section 2), the harness loop that
turns the AI's replies into tool calls and results (sections 4, 5 and 9), and
the node that runs file tools under the scope rules and keeps the journal
(`galamay-node`, sections 6 to 8).

The crate has two faces:

- a Rust API, `Engine`, for the desktop app;
- `galamayd`, a binary that exposes the same API as newline-delimited JSON on
  stdin and stdout.

## Rust API

```rust
let mut cfg = EngineConfig::new(data_dir);   // ports 47615..=47624, system clock
let engine = Engine::start(cfg).await?;      // opens the node (runs its recovery), binds 127.0.0.1
let code = engine.start_pairing()?;          // six digits, 120 seconds, one use
let mut events = engine.subscribe();         // EngineEvent stream
engine.add_scope("C:/Users/me/Downloads", Access::ReadWrite).await?;
engine.decide(&task, vec!["c1".into()], true, Remember::Once).await?;
engine.undo(&task, None).await?;
engine.stop().await;                         // releases the data folder
```

| Method | What it does |
| --- | --- |
| `Engine::start(EngineConfig)` | Opens the node on the data folder, loads the pairing record, binds `127.0.0.1` and serves. |
| `port()` | The port the link listens on. |
| `recovery()` | What the node's recovery found at start. |
| `start_warnings()` | Warnings from the start, such as a damaged pairing record. |
| `subscribe()` | A new receiver of `EngineEvent`s. |
| `status()` | Port, whether the extension is connected (and its version), the paired origin, whether a code is active, the number of open tasks. |
| `start_pairing()` / `cancel_pairing()` | Opens a new code (voiding any earlier one) / voids it. |
| `unpair()` | Forgets the paired extension and closes every connection. |
| `scopes()`, `add_scope(path, access)`, `remove_scope(path)` | Granted folders. A change sends the instruction block again to every chat tab. |
| `tasks()`, `journal(task)` | Tasks and steps the journal knows, including tasks from before a restart. |
| `live_tasks()` | Tasks that are not ended, with state, goal and step count. |
| `pending_approvals()` | Calls waiting for a decision, per task. |
| `decide(task, call_ids, allow, remember)` | Approves or denies calls, exactly like the extension's `decision`. |
| `stop_task(task)` | Like the extension's stop button. |
| `undo(task, step)` | Undoes a task or one step; an open task is stopped first. |
| `stop()` | Closes the listener and every connection, lets a running call finish, releases the node. |

`EngineConfig` holds the data folder, the port (`None` scans 47615 to 47624,
`Some(p)` uses `p`, `Some(0)` lets the system choose), the clock (`SystemClock`
or `ManualClock` for tests), the real-time tick on which deadlines are checked,
the `Limits`, the node's options and the version reported in `welcome`.

## galamayd

```
galamayd --data <folder> [--port <port>]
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
| `pairing_closed` | `reason` |
| `paired` | `origin` |
| `unpaired` | |
| `task` | `task`, `tab`, `state`, `reason` (when there is one), `goal` |
| `cards` | `task`, `tab`, `cards` (section 3 `Card`s) |
| `approval_pending` | `task`, `tab`, `calls` (section 3 `CallPreview`s still undecided) |
| `approval_closed` | `task` |
| `undo_report` | `task`, `restored`, `failed` |
| `reply_ignored` | `tab`, `turn`, `reason` |
| `warning` | `message` |

### Commands

One JSON object per line on stdin, with a `cmd` field. Any command may carry
an `id` (any JSON value); it is copied into the reply. Lines longer than 1 MiB
are refused.

| Command | Fields | Result |
| --- | --- | --- |
| `status` | | `{port, connected, ext_version?, paired_origin?, pairing_open, open_tasks}` |
| `pair` | | answered with `{"event":"pairing_code","code":"123456","expires_in_secs":120}` instead of a reply |
| `cancel_pairing` | | `true` if a code was active |
| `unpair` | | `true` if an extension was paired |
| `scopes` | | `[{path, access, added_at}]` |
| `add_scope` | `path`, `access`: `"read"` or `"read_write"` | the new scope |
| `remove_scope` | `path` | `true` if it was granted |
| `tasks` | | the journal's tasks, newest first |
| `live_tasks` | | `[{task, tab, state, reason?, goal, steps}]` |
| `journal` | `task` | the task's journal entries |
| `undo` | `task`, `step` (optional) | `{task, restored, failed}` |
| `approvals` | | `[{task, tab, calls}]` |
| `decide` | `task`, `call_ids`, `allow`, `remember` (optional, `"once"` or `"task"`, default `"once"`) | `null` |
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

- **Second connection.** A newer authenticated session replaces the older
  one, which is closed with code 1000 ("replaced by a newer session").
- **Connections.** At most 16 at once. At the limit the oldest connection that
  has not said `hello` is closed with code 1013; authenticated sessions are
  never closed to make room. A connection without a successful `hello` lives
  at most 30 seconds (engine clock). The HTTP upgrade must arrive within 10
  seconds and fit in 8 KiB.
- **Rate.** A connection may send 400 messages in a burst and 200 per second
  on average; beyond that it is closed with code 1008.
- **Pairing.** While an extension is paired, only its origin can open the
  link, so another extension cannot pair until the user unpairs. Pairing
  again from the same origin replaces the token.
- **Conversations.** Each tab shows one `chat`. A `chat_ready` with a new
  `chat` ends the tab's open task with `stopped` and cancels its approval. An
  `assistant_done` whose `chat` is not the tab's current one gets `error`
  `bad_message` and is not acted on. Calls run at most once per
  `(tab, chat, turn, call id)`; keys of earlier chats are kept, so going back
  to an earlier conversation runs nothing twice.
- **Card ids** are `<task>:<step>:<call id>`, so ids stay unique across steps.
- **Card statuses.** A call not run because an earlier call failed is
  `skipped`. A call not run because its task ended is `failed` with an
  explanation.
- **Calls after a blocked call** are not offered for approval; they are
  skipped.
- **Execution.** Calls run one at a time so a stop takes effect between them;
  a call that changes a file an earlier call of the same batch overwrote runs
  together with that call, because the node allows such a file to differ from
  its preview only within one `execute`.
- **Effects** in an approval: `copy` and `move` carry `from` and `to`; every
  other operation carries `path`.
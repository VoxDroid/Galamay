# Galamay desktop app

The Tauri app that hosts the engine (`crates/galamay-engine`): it pairs the
browser extension, grants folders, answers approvals and shows the history
with undo. It depends on the engine crate only.

## Files in the data folder

The data folder is `--data-dir=<folder>` when given, then the
`GALAMAY_DATA_DIR` environment variable, then `engine` in the app's local
data folder (`%LOCALAPPDATA%\com.galamay.desktop\engine` on Windows).

- The engine's files: `pairing.json`, `engine-tasks.jsonl` (each task's goal,
  state and reason, kept across restarts), `engine-calls.jsonl` (the replies
  the engine handled and the calls it accepted, so that a reply the extension
  sends again after a restart does nothing; if it cannot be read or written,
  the engine acts on no reply from the AI and says so in a start warning) and
  the node's journal. See `crates/galamay-engine/README.md`. A `pairing.json`
  written for an earlier wire version (1 or 2) is not carried over: the app
  starts unpaired and says on the Status screen that the extension has to
  pair again.
- `desktop-prefs.json`: what closing the window does, as
  `{"close_window":"ask"}`, `"tray"` or `"quit"` (see Closing the window
  below). A file that cannot be read is renamed to
  `desktop-prefs.json.damaged` and the app starts from "ask". The
  `close_notice_seen` that earlier versions wrote is ignored, so the app asks
  again until a choice is remembered or set, and it is dropped the next time
  the file is saved.
- `desktop-tasks.json`: written by earlier versions of this app, which kept
  their own copy of task goals and states. This version neither reads,
  writes nor deletes it; the history comes from the engine alone. Tasks that
  only that file knew show in the history without their goal and state if the
  journal still has them, and not at all otherwise. The file can be deleted by
  hand.

## Closing the window

While the engine runs, closing the window does what Settings says under
"When you close the window":

- **Ask every time** (the default): the window asks whether to keep
  running in the tray or quit. A "Remember my choice and stop asking" box,
  never ticked beforehand, makes the answer the setting. **Cancel**, or
  Escape, closes the question, leaves the window open and keeps nothing. If
  the window's page has not loaded, there is no question and the window
  hides.
- **Keep running in the tray**: the window hides; the engine keeps running
  and the tray icon opens the window again.
- **Quit Galamay**: Galamay quits.

While the engine is not running (it failed to start, or has stopped),
closing the window always quits. **Quit Galamay** in the tray menu always
quits. A change in Settings is saved at once; if the file cannot be
written, the change holds until Galamay quits and the screen says so.
Settings also shows the app's version and the data folder.

## History order

The History screen lists tasks newest first, by the time each task started
as the engine records it, to the millisecond, and tasks that started in the
same millisecond by task id, the greater first. That is the engine's own
order for `tasks()`. The screen shows the start only to the minute, but the
order is decided before any rounding, so two tasks started in the same
second keep the order they started in.

## Checks

```
pnpm check
```

runs, in order: the emoji check, type checks, lint, the unit tests (Vitest),
`cargo fmt`, `cargo clippy`, the command-layer tests against a real engine,
the release build, a start-and-stop smoke test and the real-window tests.
The real-window tests need tauri-driver
(`cargo install tauri-driver --locked`), the release build and the Edge
WebDriver that matches the installed WebView2, which `pnpm e2e:setup`
downloads into `.tools/`; `pnpm e2e` runs that setup first. The
real-window tests keep their temporary folders under `%PUBLIC%\galamay-e2e`,
or under `GALAMAY_E2E_ROOT` when it is set, and write screenshots to
`test/screenshots`. The real-window tests play the extension with a WebSocket
client that pairs by CPace as the extension does (`test/e2e/cpace.ts`, checked
against `crates/galamay-protocol/fixtures/link/vectors.json` by a unit test).

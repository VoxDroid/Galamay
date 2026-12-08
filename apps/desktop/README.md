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
- `desktop-prefs.json`: whether the "keeps running in the tray" notice was
  answered.
- `desktop-tasks.json`: written by earlier versions of this app, which kept
  their own copy of task goals and states. This version neither reads,
  writes nor deletes it; the history comes from the engine alone. Tasks that
  only that file knew show in the history without their goal and state if the
  journal still has them, and not at all otherwise. The file can be deleted by
  hand.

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

# Galamay desktop app

The Tauri app that hosts the engine (`crates/galamay-engine`): it pairs the
browser extension, grants folders, answers approvals and shows the history
with undo. It depends on the engine crate only.

## Files in the data folder

The data folder is `--data-dir=<folder>` when given, then the
`GALAMAY_DATA_DIR` environment variable, then `engine` in the app's local
data folder (`%LOCALAPPDATA%\com.galamay.desktop\engine` on Windows).

- The engine's files: `pairing.json`, `engine-tasks.jsonl` (each task's goal,
  state and reason, kept across restarts) and the node's journal. See
  `crates/galamay-engine/README.md`.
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
the release build, a start-and-stop smoke test and the real-window tests
(tauri-driver and the Edge WebDriver, set up by `pnpm e2e:setup`). The
real-window tests keep their temporary folders under `%PUBLIC%\galamay-e2e`,
or under `GALAMAY_E2E_ROOT` when it is set, and write screenshots to
`test/screenshots`.

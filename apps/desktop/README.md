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
- `desktop-prefs.json`: what closing the window does, whether Galamay
  starts in the tray when Windows starts it, and whether it notifies while
  the window is closed, as
  `{"close_window":"ask","start_in_tray":false,"notify_when_hidden":true,"bypass_on":false}`
  (`close_window` is `"ask"`, `"tray"` or `"quit"`; see Closing the window,
  Starting with Windows, Notification and Approval mode below). A missing
  field reads as `"ask"`, `false`, `true` and `false`. A file that cannot be
  read is renamed to `desktop-prefs.json.damaged` and the app starts from
  those. The `close_notice_seen` that earlier versions wrote is ignored, so
  the app asks again until a choice is remembered or set, and it is dropped
  the next time the file is saved.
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
Settings also shows the keys, the app's version and the data folder.

## Starting with Windows

Settings, under "When Windows starts":

- **Start Galamay when you sign in to Windows** adds a value to
  `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`
  (written directly through the `windows-registry` crate, no plugin) that
  starts `galamay.exe --autostart`; turning it off removes the value, and the
  matching `Explorer\StartupApproved\Run` value if Windows added one.
  Its name is `Galamay`. When a data folder
  was given with `--data-dir=` or `GALAMAY_DATA_DIR`, the value is named
  `Galamay (<data folder>)` and passes `--data-dir=<data folder>`, so each
  data folder has its own. The box shows what Windows has, read each time
  the window loads; it is not kept in the data folder. If Windows refuses,
  the box stays as it was and the screen says so.
- **Start in the tray** (`start_in_tray` in `desktop-prefs.json`): when
  Galamay is started with `--autostart` and this is on, the window stays
  hidden and Galamay waits in the tray; the tray icon, or starting Galamay
  again, opens it. If the engine cannot start, the window opens anyway.
  Started any other way, Galamay always shows its window.

## Copying

A **Copy** text button sits next to the pairing code, the data folder in
Settings, each granted folder, each path in an approval and in a task's
steps, a step's note and a task's reason. It writes the text to the system
clipboard with the window's own `navigator.clipboard.writeText`, answering
the click, so it needs no Tauri permission and no plugin, and the page can
write the clipboard but never read it. A path is copied whole, as it is shown
when shown whole, with this system's separators; a hidden character is
copied as its escape, never as itself. "Copied" shows for two seconds once the
write is accepted, "Not copied" for four if the window's browser engine
refuses it. The engine is not known to report a Windows clipboard it could
not open (one held by another program, or a process not allowed to use it),
so "Copied" says the write was accepted, not read back. Galamay never clears the clipboard and
never logs what it copied, a pairing code included.

## Notification

While the window is hidden and more changes wait for an answer than
before, Windows shows a notification from Galamay: "2 changes wait for your
answer." It says how many and nothing else, no file or folder name. A click
on it while it is on screen opens the window at Approvals. Settings, under
"While the window is closed", turns it off (`notify_when_hidden`). It is
shown from the app's Rust side with `tauri-winrt-notification`; the
window's page has no permission to show notifications. Windows shows it
under Galamay's name only for an installed copy, which has a Start menu
entry; a copy run from `target\debug` or `target\release` shows it under
PowerShell's, as the Tauri notification plugin does, and Windows' own
settings can silence it either way.

## Questions before an irreversible step

Every Undo asks first, the one in the notice after a crash included: an
undo cannot itself be undone. Removing a granted folder asks first too. The
question shows, in the engine's words (`Engine::scope_removal`), what
removing it changes, such as a read-only folder becoming writable through an
outer read and write grant, or only its listing being corrected; nothing in
the folder is deleted. Afterwards the screen shows what is true now, from
`Engine::remove_scope_report`.

## Approval mode

Settings, under "Approval mode", sets the engine's mode (protocol section 7,
"Approval modes"), each with one line saying what it lets go ahead without
asking:

- **Manual**: asks before every change.
- **Accept edits**: new files and folders, and copying or moving a single
  file without replacing one, go ahead without asking. Replacing a file goes
  ahead without asking until the AI has read a file's content in this task.
  Deleting and moving a folder always ask. After the AI has read a file's
  content, changes in places where programs run files by themselves (such as
  .git, .vscode, build and test configuration, scripts) ask too.
- **Auto**: creating, copying or moving a single file, and replacing a file
  go ahead without asking. Deleting and moving a folder go ahead without
  asking until the AI has read a file's content in this task; then they ask.
  After the AI has read a file's content, changes in places where programs
  run files by themselves (such as .git, .vscode, build and test
  configuration, scripts) ask too.
- **Bypass**: nothing asks. Blocked folders stay blocked and every change
  can be undone. Galamay goes back to Manual when it restarts.

Under the modes: "In every mode, changes happen only inside folders you
granted, and everything can still be undone."

Lowering the mode takes effect at once; the engine then offers again any
waiting calls the higher mode would have let run. Going up to Accept edits
takes effect at once when nothing waits for an answer. Raising it to Auto or
Bypass, or to Accept edits while changes wait, asks first, like the close question: the focus starts
on **Cancel**, and Cancel or Escape change nothing. If changes wait for an
answer, the question says how many of them will then run at once, as the
engine counts them (`Engine::would_run_without_asking`). If the engine
cannot save a raise, the mode stays as it was and the question says so.

The Approvals screen always shows the mode in force with its line, and the
tray icon's tooltip names it. While Bypass is on, a band on every screen
says so, with **Back to Manual**. The app keeps `bypass_on` in
`desktop-prefs.json` while Bypass is on; when Galamay next starts, the
engine is in Manual and the window says once that the mode is back to
Manual. The browser extension can only lower the mode; when it does, the
window shows the new mode at once and says that the extension changed it.

## Keyboard

- Ctrl+1 to Ctrl+6 open Status, Pairing, Folders, Approvals, History and
  Settings; the focus goes to the section's heading. Not while the close
  question is open.
- Escape is Cancel in every open question: the close question, a
  confirmation (Unpair, Undo, Allow changes, Remove) while the focus is
  in it, and the folder grant panel while the focus is in it. The focus then
  goes back to the button that asked the question (for the close question,
  to where it was before).
- The grant panel puts the focus on its first choice when it opens.
- A delete or a replacement is allowed by holding Enter or Space.

Settings lists these under "Keyboard".

## History filter

Above the list, **Find** keeps the tasks whose request, reason or state word
holds every word typed, ignoring case, and **State** keeps one state (only
states that occur are offered, with their counts). Both work on the rows
already loaded, never asking the engine, keep the order below, and start the
list again at its first hundred rows. **Clear** empties both.

## Who allowed a change

Each step in a task's detail ends with who let it run, as the engine's
journal records it: **You allowed this** (answered once), **You allowed this
for the task**, **Allowed for the task earlier** (it ran without asking
because the tool had been allowed for the task), or **Allowed without asking:**
and the approval mode's name. Steps recorded before the journal kept this say
nothing.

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

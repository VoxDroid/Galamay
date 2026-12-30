# Galamay desktop app

The Tauri app that hosts the engine (`crates/galamay-engine`): it pairs the
browser extension, grants folders, answers approvals and shows the history
with undo. It depends on the engine crate only.

## Files in the data folder

The data folder of a portable copy is always the program's own folder. Else
it is `--data-dir=<folder>` when given, then the `GALAMAY_DATA_DIR`
environment variable, then `engine` in the app's local data folder
(`%LOCALAPPDATA%\com.galamay.desktop\engine` on Windows).

A copy is portable when a file named `portable.txt` lies beside
`galamay.exe`, as in the portable zip; a copy that an installer put there
ignores such a file. The window's browser data is then in
`webview` in the same folder. Because the whole folder is the data folder,
no tool can write in it and no command can run from it, the program included.
Windows shows its notifications under the name of PowerShell, because they
need a Start menu entry to have their own.

The folder has a `.gitignore` that leaves out everything in it, so a copy
unpacked inside a repository is not committed with it.

- The engine's files: `pairing.json`, `engine-tasks.jsonl` (each task's goal,
  state and reason, kept across restarts), `engine-calls.jsonl` (the replies
  the engine handled and the calls it accepted, so that a reply the extension
  sends again after a restart does nothing; if it cannot be read or written,
  the engine acts on no reply from the AI and says so in a start warning) and
  the node's journal. See `crates/galamay-engine/README.md`. A `pairing.json`
  written for an earlier wire version (1 or 2) is not carried over: the app
  starts unpaired and says on Home that the extension has to
  pair again.
- `desktop-prefs.json`: what closing the window does, whether Galamay
  starts in the tray when it starts at sign-in, and whether it notifies while
  the window is closed, as
  `{"close_window":"ask","start_in_tray":false,"notify_when_hidden":true,"bypass_on":false,"look":{"style":"lively","text":"medium","theme":"system","spacing":"roomy"},"language":"en","look_for_updates":true}`
  (`language` is `null` when it follows the system; `close_window` is `"ask"`, `"tray"` or `"quit"`; see Closing the window,
  Starting at sign-in, Notification and Approval mode below). A missing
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

## The window

The window draws its own title bar and has five places: Home, Approvals,
History, Folders and Settings. Everything else is a page behind Settings.
The arm on Home and the tag it holds are `src/lib/components/Stage.svelte`
(when it moves: `src/lib/stage.ts`; its shape: `design/arm`). Settings, Look
sets the movement (lively, still, or simple without the arm), the text size,
the colours, the spacing and the language; see the Look section of
`docs/design.md` and `docs/translating.md`.

Pages behind Settings that the sections below do not describe:

- **Scheduled messages**: messages sent into an open chat at a set time
  (protocol section 12).
- **Skills**: the skills, saved prompts, your own commands, roles and hooks.
- **Privacy and web**: masking, the access of new chats, folder notes,
  instruction files and the web tools.
- **For developers**: the extra tools, the tool server for other programs and
  the control server (protocol sections 10 and 11).

On Home, each chat has switches for asking other chats and for taking work from
them (protocol section 13).

## Updates

A build with `tauri.release.json` looks for a newer release on GitHub 30
seconds after the start and then twice a day (`src-tauri/src/updates.rs`),
unless that is turned off under Settings, About. It installs only when the
user says so, and only an installer signed with the project's key. Every
other build has no updater and says so. See `docs/releasing.md`.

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

## Starting at sign-in

Settings, under "When you sign in":

- **Start Galamay when you sign in to your computer** adds, on Windows, a
  value to
  `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`
  (written directly through the `windows-registry` crate, no plugin) that
  starts `galamay.exe --autostart`; turning it off removes the value, and the
  matching `Explorer\StartupApproved\Run` value if Windows added one.
  Its name is `Galamay`. When a data folder
  was given with `--data-dir=` or `GALAMAY_DATA_DIR`, or the copy is portable, the value is named
  `Galamay (<data folder>)` and passes `--data-dir=<data folder>`, so each
  data folder has its own. On Linux it writes
  `~/.config/autostart/com.galamay.desktop.desktop` (for an AppImage with the
  path of the AppImage itself), on macOS
  `~/Library/LaunchAgents/com.galamay.desktop.plist`; another data folder adds
  a number to the name. An entry the desktop's own settings switched off
  counts as off. The box shows what the system has, read each time
  the window loads; it is not kept in the data folder. If the system refuses,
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
before, the system shows a notification from Galamay: "2 changes wait for your
answer." It says how many and nothing else, no file or folder name. A click
on it while it is on screen opens the window at Approvals (not on macOS). Settings, under
"While the window is closed", turns it off (`notify_when_hidden`). It is
shown from the app's Rust side with `tauri-winrt-notification`, and with
`notify-rust` on Linux and macOS; the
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

- **Manual**: asks before every change and every command.
- **Accept edits**: new files and folders, and copying or moving a single
  file without replacing one, go ahead without asking. Replacing a file goes
  ahead without asking until the AI has read a file's content in this task.
  Deleting and moving a folder always ask. After the AI has read a file's
  content, changes in places where programs run files by themselves (such as
  .git, .vscode, build and test configuration, scripts) ask too. Commands
  always ask.
- **Auto**: creating, copying or moving a single file, and replacing a file
  go ahead without asking. Deleting and moving a folder go ahead without
  asking until the AI has read a file's content in this task; then they ask.
  After the AI has read a file's content, changes in places where programs
  run files by themselves (such as .git, .vscode, build and test
  configuration, scripts) ask too. Commands ask, unless one of your rules allows them.
- **Bypass**: nothing asks, commands included, except the clipboard and
  screenshots. Blocked folders stay blocked,
  file changes can be undone, commands cannot. Galamay goes back to Manual
  when it restarts.

Under the modes: "In every mode, file changes happen only inside folders you
granted and can still be undone. Commands run only in folders where you
turned them on, are not limited to your granted folders, and cannot be
undone." (The engine's earlier sentence, "everything can still be undone",
stopped being true with commands.)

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

- Ctrl+1 to Ctrl+6 open Home, Pairing, Folders, Approvals, History and
  Settings, Ctrl+7 Processes, Ctrl+8 Help and Ctrl+9 About; the focus goes
  to the section's heading. Not while the close or quit question is open.
- Escape is Cancel in every open question: the close question, a
  confirmation (Unpair, Undo, Allow changes, Remove) while the focus is
  in it, and the folder grant panel while the focus is in it. The focus then
  goes back to the button that asked the question (for the close question,
  to where it was before).
- The grant panel puts the focus on its first choice when it opens.
- A delete or a replacement is allowed by holding Enter or Space.

Settings lists these under "Keyboard".

## What a change writes

An approval for a call that writes or edits a text file shows the engine's
`content` preview: the first lines of a new file, or the changed lines with
context. An added line starts with `+` and a removed one with `-`, each with
a word ("Added", "Removed") for screen readers, on the design's diff colours;
lines left out show as a gap with the engine's text; "Not all of it is
shown." when the engine cut it. Plain text only.

## Commands

On the Folders screen each read and write folder has the switch "Let the AI
run commands in this folder.", off by default, followed by the sentence
"Commands are not limited to your granted folders, can use the network, and
cannot be undone by Galamay." Turning it on asks first (Cancel and Escape
keep it off). Turning it off at once when none of the AI's processes run in
that folder; otherwise it asks: **Turn off and stop them**, **Turn off, keep
them running**, or Cancel.

An approval for a command (`risk` `run`) says "Run a command.", the same
sentence, the program, every argument as a numbered list, the exact command
line, the folder, and whether it runs in the background (with its time
limit) or how long Galamay waits for it. Nothing is shortened. Allowing it
needs a held press, and there is no "allow for the task" box. In History a
command step shows its line, folder and how it ended (exit code and run
time, from the journal's note) and "Cannot be undone", with no Undo; the
undo report lists commands it could not reverse with the engine's reason.

## Processes

The Processes page, behind Settings (Ctrl+7), lists the AI's processes: running ones
first, then ended ones, then those of earlier runs of Galamay under "From
earlier runs" (for example "left running when Galamay quit; Galamay can no
longer stop it", with its process id). Each row shows the command,
its state in the engine's words, the exit code, when it started and how
long it has run, ticking each second from what the engine last said. A row
opens to its folder, chat, ids, who allowed it (from the journal), time
limit, and its output: up to 2,000 recent lines, fetched as the engine says
new lines came (at most four times a second), with "Follow the end", copy,
and lines written to standard error marked "err". **Open log** opens the
log file in the program the system uses for text; only a file inside the
engine's log folder is opened, found by the task and step, never a path
from the window. **Stop** asks first and always works; a command in the
foreground also has **5 more minutes** and **To background**; a time limit
in minutes can be set or cleared. Settings shows how many run, the tray
tooltip names that count, and a notice from the engine (failed, stopped at
its limit, too much output) shows on Home and, while the window is
hidden and notifications are on, as a notification naming only the
process id.

## Quitting while processes run

Quitting from the tray, from the close question, or by closing the window
when Settings says to quit, asks first while any of the AI's processes run:
"N processes started by the AI are still running. Quitting Galamay stops
them." When background processes were started with "Leave background
processes running", it says how many are left running and that Galamay can
then no longer stop or watch them. The focus starts on **Cancel**; Escape
keeps Galamay running. Without a window to ask in, Galamay quits.

## Settings for commands

Under "Commands", kept by the engine in `process-settings.json`: when
Galamay quits (stop the AI's processes, the default, or leave background
processes running), local time and time zone in results (while commands are
on, the default, or never), process logs (7 days, the default, or until
cleared) with **Clear now**, which asks first, and the longest wait for a
command in the foreground (600 seconds by default, 60 to 3,600).

## Tools

The Tools page (protocol section 6, "Connected servers") is one grid with one
card for each connection, added or not: the ready-made ones
(`src/lib/ready-servers.ts`) and any other server. What is added, or whose
program is on this computer (`detect_programs` looks only whether files
exist), comes first. A card has the name, what it is for, one switch, one line
of how it is doing with the button that fixes it (**Try again**, **Sign in**, a
box for a new token), and **Details**: the program, its arguments and its
start folder or the address, the names of its environment entries or headers,
what a failure said, the steps on the other side, the server's tools, **Edit by hand** and **Remove**, which
asks first. While the approval mode asks, Details also has Ask, Allow and
Block and each tool's **Allow without asking**; in Bypass only Block is there.
A tool's description is shown as "The server says: ..." in plain text.

A saved server is a ready-made card only when it reaches that address, or is
started by that launcher (`uvx`, `npx`, or `cmd` with exactly Roblox's script)
with that package first; anything else is a card of its own. The card says the
saved name when it differs. The focus stays on what was pressed while it is
saved, goes somewhere near when that goes away, and Escape leaves any open
form or question.

Switching a ready-made program on the first time shows its whole command line
and asks: Galamay will start it with your rights each time it runs. A
ready-made address that takes a token asks for it and says where it goes; no
other asks.

**Add another** is one box for a command line, an address or the JSON block a
README gives (`mcpServers` or `servers`; `command`, `args`, `env`, `cwd`,
`url`, `headers`). `src/lib/paste.ts` reads it, a bare program name is looked
up with `find_program`, placeholders such as `<token>` are asked for (for each
server apart, each field saying which server it is for and where it goes), and
before anything is saved the question shows every command line, argument,
folder, address, environment entry and header, since pasted text can come from
anywhere. Only secrets wait for **Show the values**: a name that sounds like
one, or a value that was typed as one. The others can change which code runs.

**Edit by hand** takes a program (full path, arguments one per line, an
optional starting folder, environment entries `NAME=value`) or an address (URL
and an optional token, sent as `Authorization: Bearer`; `https://`, or
`wss://` for a WebSocket, and `http://` or `ws://` for this computer only,
checked before saving), with a time limit per call (1 to 3,600 seconds, 120 by
default). An `Authorization` header that is no `Bearer` token is kept unless a
token is typed in its place or **Remove that header** is ticked. Changing how a program is started asks first. The window says that a
token and environment entries are stored unprotected in `mcp-servers.json` in
the data folder. Every change is saved as the whole set with `set_mcp_config`,
which the engine checks.

Below the grid are the ways to Skills and prompts, to Roles, commands and
hooks, and the extra tools.

A server at an address that answers 401 shows **Sign in** (OAuth).
`prepare_sign_in` finds the service, and the question names every host, warns
when the access goes to a host apart from the page's (the button then reads
"Open the page anyway"), says when the access is wider than this server, says
when it is not the server's own, and takes a client ID if the service does not
register programs itself. `start_sign_in` opens the browser from Rust; the
address never reaches the window. The row then shows waiting (with Cancel),
signed in with the host and scopes, or the reason it failed, and **Sign out**.

An approval for a server tool (`risk` `external`) shows "This tool comes
from a program Galamay does not control. Galamay cannot limit it to your
folders or undo it.", the server, the tool, and the arguments in full as the
engine gives them ("Not all of it is shown." when it cut them), with what
the server says of the tool marked as the server's words. It needs a held
press and has no "allow for the task" box.

Under the list are ready-made connections (`src/lib/ready-servers.ts`):
Blender, Roblox Studio, a web browser, Chrome DevTools, documents,
programming guides, GitHub and Figma, each with its steps. They ask the same
question before anything starts.

## Attachments

Settings, under "Attachments", kept by the engine in
`attachment-settings.json`: **Send long results as an attached text file**
(off by default) and **Let the AI attach files to the chat** (on by
default), each noting that attachments may count against the chat site's
upload limits.

## About and Help

About shows the version, "Developed by VoxDroid", the project's address
(opened in the default browser only when clicked, through a fixed address
in the app), the licence (MIT or Apache 2.0), the data folder with Copy, and
the updates: the only request the app makes by itself is its look for a newer
version on GitHub, and it can be turned off there. Help, named "How to use
Galamay", has the first steps with what is done already, requests to copy and
try, and short answers on pairing, folders, approvals and modes, commands and
processes, tool servers, History and Undo, and what to do when a chat site
changed.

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

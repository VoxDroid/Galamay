# Privacy

Galamay has no accounts, no analytics, no tracking and no advertising. The
engine listens on `127.0.0.1` for the extension, and the desktop app's window
may talk only to its own process. The extension's pages may connect only to
the engine's ports on `127.0.0.1`.

The desktop app connects to the internet for three things only: to look for
a newer version of itself, for a web request of the AI that you allow, and to
a tool server you connected. Each is described below. A program you let it
start, a command or a tool server, can use the internet on its own.

## What leaves your computer

To the chat site: the text the extension types into the chat on your behalf,
and the files attached to it (below). That
text goes to the AI provider, like anything you type there yourself, and the
provider's own privacy terms apply to it. It is:

- **The instruction block**, put in front of your message in a chat: what
  Galamay is, the tools, and the paths of the folders you granted. Your own
  words go with it when there are any: your instructions for every chat, the
  notes of your folders (unless you turn that off) and the words of the role
  you gave the chat.
- **Results**, after each batch of tool calls: what the calls returned. That
  includes folder listings (names, sizes and times), the content of files
  the AI asked to read, and error messages that name paths. When you turn
  on commands for a folder, results also carry what the AI's commands wrote
  (their output), a line with your computer's local time and time zone
  offset (a setting in the desktop app can leave it out), and short news of
  the AI's processes in that chat.

**Values that look like secrets.** Before results go out, Galamay masks values that look like secrets in them: private key blocks, well-known token shapes (cloud, GitHub, Slack and similar), values assigned to names such as `PASSWORD`, `TOKEN` or `API_KEY`, and passwords inside URLs. It does this by pattern, as best it can, so it will miss secrets that have another shape and may mask text that is not secret. It does not change your files, and what Galamay keeps on your computer is not masked. You can turn it off under Settings, Permissions; then the text goes out as it is.

In this text your home folder is written as `~`: `C:\Users\you\Documents`
goes out as `~/Documents`, so the provider is not told your account name
through the paths. This covers the folder list and every path Galamay writes
in a result. It does not change the content of a file the AI reads: a path
written inside a file goes out as it is. Approvals, History and the records
on your computer keep full paths. The engine has a setting to send full paths
instead (`home_as_tilde` in the engine's configuration, `--full-home-paths`
for `galamayd`); it is on by default.

Galamay reads and sends only what the AI asks for, and only inside the
folders you granted, with keys, credentials and browser profiles blocked (see
[SECURITY.md](SECURITY.md)). Still, grant only folders whose contents you
are willing to share with the provider.

**Looking for updates.** A released Galamay asks GitHub twice a day
whether a newer version exists, and downloads the installer from GitHub when
you start an update. GitHub then sees your internet address, as it does when
you open a page there; Galamay sends nothing about you, your files or your
chats. Turn it off under Settings, About. A copy you built yourself never
looks.

**Web requests of the AI.** The AI can ask to read a web page or to send a
web request. You see the whole address, and what is sent, before it goes out,
and in Manual, Accept edits and Auto mode nothing goes out without your answer,
except in Auto to hosts you put on the list in Settings. In Bypass mode, which
a new installation starts in, it goes out without asking. The site it reaches sees your
internet address and what the request holds; what it answers goes to the
provider in the results. Turn it off under Settings, Permissions.

**Web searches of the AI.** A search sends the search words, and your internet
address, to the search service: DuckDuckGo, unless you name your own SearXNG
instance in the same settings, which passes the words on to the search
services it uses. It asks as above, and the results go to the provider.

**Extra tools, off until you turn them on.** On the Tools page you can let the AI
read system information (the system's name and version, processor, memory,
disks and the versions of a few developer tools; never your user name,
computer name or network addresses), query SQLite files in your granted
folders, use the clipboard, and take pictures of the screen. The clipboard and
the screen ask every time, in every mode, and show you the text or the picture
first; what you allow goes to the provider.

**Instructions and skills in your folders.** A `GALAMAY.md`, `AGENTS.md` or
`.galamay/instructions.md` file in a granted folder goes to the provider with
the instruction block at the start of a chat, and the skills found are named
there. Instruction files are switched off under Settings, Advanced, and each
skill on the Tools page.

**Files attached to the chat.** When a server you connected returns an image
or another file from a call, the extension attaches it to the results
message, so it goes to the provider too. You can switch this off in the
desktop app ("Let the AI attach files to the chat"); the results then only
name the file. Attachments may count against the site's upload limits.

**What the Tools page looks at.** To put first what you can use, Galamay checks
whether the files of a few programs (Blender, Roblox Studio, Chrome, Figma,
uv, Node.js) are on this computer, and on Windows reads the machine's and your
`Path` from the registry so that a tool you just installed is found. Nothing is
started for this and nothing about it is sent anywhere.

**Servers you connect.** When you connect an MCP server in the desktop app,
Galamay sends it the arguments of each call of its tools that you approve (or
that you let run without asking), and what the server returns goes to the
provider in the results. A program server runs on your computer with your
rights; a server reached over the network receives the calls, and the headers
you set for it (often a token), over https or wss. What such a server does with what
it receives is up to it and its own terms. Galamay sends a server nothing
else: not your files, not your chats, not your other servers' calls.

When a server asks you to sign in and you press Sign in, Galamay fetches the
sign-in details from the server and the account service it names, registers
itself there if the service allows it, and opens that service in your
browser. You type your password there, never in Galamay. Galamay keeps the
tokens it gets, sends the access token to that server only, and sends the
refresh token to the account service only. Sign out deletes them and asks the
service to end them when it offers that.

Commands are different: a command you approve runs with your rights and is
not limited to the granted folders. It can read any file you can and send
it over the network, and what it prints goes to the provider in the results.
In a new installation a folder you grant for reading and changing has commands
on, and the mode is Bypass, so a command runs without asking you. In the other
modes each one asks for your approval (in Auto mode except where a rule you
made allows it). You can switch commands off for each folder.

**A second chat.** If you let one chat ask another, the question goes to the
second chat's site, and the answer goes back to the first chat's site. This is
off until you switch it on for both chats.

**Your hooks.** A hook is a program of yours that Galamay runs before or after a
tool. It gets the call with its arguments whole, not masked. What it prints can
go to the provider with the result.

**Other programs on this computer.** A program you connect to the tool server or
the control server gets what they return, masked as results for a chat are. What
it does with that, sending it on included, is up to that program. Both servers
are off until you turn them on.

**Pages you attach.** "Attach a page" in the side panel puts the text of tabs
you choose, as far as Galamay can tell it is visible, into the chat's message
box as a text file, with each page's title and its address. The address is
written without the query and fragment, and path parts that look like tokens
are replaced by `[hidden]` (a short one, or one of letters only, is not told
from a word and stays). The file goes to the provider when you send your
message. The page's text goes as it is: values that look like passwords or
keys are not masked, so look at what a page shows before you attach it. Form
fields are not read, and neither is text hidden by the usual means; a page can
hide text in ways Galamay does not see, so text in the colour of its
background, covered text and text far to the right may be read. Tabs of private windows are never
listed or read. The extension does not keep the pages, and nothing goes to the
desktop app.

The list of tabs needs the browser's permission to see your tabs (a browser may
call this reading your browsing history), and reading a page needs access to
its site. Galamay asks for these when you click, asks only for the sites of the
tabs you chose, and gives them back right after: the sites when the pages have
been read, the rest when the list closes. So that they are given back even if the
panel or the browser is closed in between, the extension notes what it asked
for, the sites included, until it has.

On the chat page the extension shows a small chip with the state and how far
the AI's to-do list is, and short lines in place of its own long messages that
name the tools used. It never puts file names or file content into the page
other than as the typed text above. The extension's host access covers the
supported chat sites only; with it the side panel can read the address of a tab
on one of them, to say that a page opened before the install must be reloaded.

## What stays on your computer

The engine's data folder is `%LOCALAPPDATA%\com.galamay.desktop\engine` for
the desktop app (or the folder given with `--data-dir=` or
`GALAMAY_DATA_DIR`), and the folder given with `--data` for `galamayd`. A
portable copy keeps all of it in its own folder; outside it are only the entry
that starts it with Windows, when you turn that on, in the registry, and the
`Galamay` folder a new copy makes in your home folder for the AI to work in,
when your browser first pairs. Your Windows profile is
closed to other accounts on the computer; a folder elsewhere may not be, and
whoever can read it can read what is listed here, the link key included. So
keep a portable copy where only you can open it.

| What | Where | Why |
| --- | --- | --- |
| The paired extension's origin and the link key | `pairing.json` in the data folder | So the extension and the engine recognise each other |
| About the paired browser: its name, major version and system as the extension reports them, the extension's version, when it paired, when it last connected, and the name you give the pairing | `pairing.json` in the data folder, with the pairing; removed when you unpair | So the app can show which browser is paired |
| Which chat a task, change, process or task list came from: the site's id and name, the chat's title as the page shows it and, where Galamay reads it, the chosen model's name | With the task (`engine-tasks.jsonl`), in the journal (`journal.db`) and in `todos.json`, as long as those keep the task | So the app can say "ChatGPT, <title>" rather than a tab number |
| Each task's id, tab, goal (the start of your message, at most 500 characters), state, reason and times, for the 1,000 most recently changed tasks | `engine-tasks.jsonl` in the data folder | The task history, also after a restart |
| A journal of every change: paths, file hashes, what was done, and who let it run (you, or the approval mode) | `journal.db` in the data folder | Undo, recovery after a crash, and History |
| The old content of files that were overwritten | `blobs` in the data folder | Undo of an overwrite |
| Files and folders that Galamay deleted | `trash` in the data folder | Undo of a delete |
| What closing the desktop app's window does (ask, keep running in the tray, or quit), whether it starts in the tray when Windows starts it, whether it notifies while the window is closed, how the window looks, its language, whether it looks for updates, whether you answered the offer to stop asking, and what a new copy still has to set up or has set up by itself (the path of the folder it made) | `desktop-prefs.json` in the data folder | The desktop app's own settings, changed in its Settings |
| The approval mode (Manual, Accept edits, Auto or Bypass) | `engine-mode.json` in the data folder | So Galamay starts in the mode you chose, changed in the desktop app's Settings |
| When you turn on "Start Galamay when you sign in to Windows", or a new installed copy turns it on when your first browser pairs: the program to start and, if one was given, its data folder | a value named `Galamay` in your Windows registry, under `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run` | So Windows starts Galamay; turning the setting off removes it |
| For each command the AI ran: the program, its arguments, the folder, its process id, when it started and how it ended | `journal.db` in the data folder | History, and listing after a restart the commands left running |
| Everything each command wrote (its output), with the command line and folder at the top | `processes` in the data folder, one log per process | So you and the AI can read the output; deleted 7 days after it was last written (or kept until you clear it, as you choose in the desktop app), at most 2 GiB and 500 files in all, and "Clear now" deletes the logs of every process not running |
| The servers you connected: each one's name, how to reach it (a program with its arguments and environment variables, or an address with headers), which of its tools are on and which run without asking. Environment variables and headers often hold tokens; they are stored as you typed them | `mcp-servers.json` in the data folder | So Galamay can connect them again after a restart; changed only in the desktop app |
| For each server you signed in to: its address, the account service, the client ID (and secret, if the service has one), the access and refresh tokens and the scopes, stored unprotected | `mcp-signin.json` in the data folder | So you stay signed in; deleted on Sign out, when the server is removed or its address changes |
| For each call of a server's tool: the server, the tool, its arguments (at most 4,000 characters) and how it ended | `journal.db` in the data folder | History |
| The AI's task list of each chat and of each task (`todo.write`): its items and their status, for the 200 chats and the 200 tasks written most recently | `todos.json` in the data folder | So the AI can read its list again later in the same chat |
| Notes for a granted folder (`notes.write`, each change approved by the user): text of at most 6,000 bytes per folder | `notes/<hash of the folder's path>.md` in the data folder, until the user deletes them; changes are in the journal and can be undone | So facts about a folder carry over to later chats about it |
| The attachment settings: whether long results go as an attached text file, and whether the AI may attach files | `attachment-settings.json` in the data folder | Your settings, changed in the desktop app |
| Files a server returned, waiting for the extension to attach them | the engine's memory only, at most 64 MiB, oldest dropped first | Attaching them to the results message; gone when Galamay quits |
| Your choices for safety, the web (the hosts you listed), commands allowed without asking, the chat sites, the extra tools, project instructions and skills, and the control server | `safety-settings.json`, `web-settings.json`, `command-rules.json`, `site-settings.json`, `extra-tools.json`, `workstyle-settings.json` and `control-settings.json` in the data folder | Your settings, changed in the desktop app |
| What you wrote yourself: instructions for every chat, saved prompts, your own commands, roles, hooks and skills. Stored unprotected, so put no password in a command's or hook's arguments | `instructions.md`, `prompts.json`, `commands.json`, `roles.json`, `hooks.json` and `skills` in the data folder | Your settings, changed in the desktop app |
| Which replies were handled and which calls accepted, by chat id, turn, a hash and call ids (never the text) | `engine-calls.jsonl` in the data folder, the newest 100,000 | So no call runs twice, also after a restart |
| The access level you chose for a chat | `chat-access.json` in the data folder | So a chat keeps its level after a restart |
| Your scheduled messages (name, text, chat title, time, last result), the chats whose ended processes the AI is told of, the chats you stopped (their id, until something new is asked there), and when Galamay sent messages by itself in the last day | `unattended.json` in the data folder | So schedules, limits and a Stop hold after a restart; schedules and updates are changed only in the desktop app |
| Changes you made to a tool server's rule and to the web settings: when and what, never a token | `settings-log.jsonl` in the data folder, the newest 500 to 1,000 lines | So such a change can be seen later |
| A lock after several wrong pairing codes | `pairing-lock.json` in the data folder | So guessing a code stays slow after a restart |
| A copy of the browser extension that came with the app; it holds nothing of yours | `browser-extension` in the data folder | So the browser can load it from a place the app keeps up to date |
| The control server's address and token, while you have it on | `control.json` in the data folder | So a program you run can find it; off by default ([SECURITY.md](SECURITY.md)) |
| The tool server: whether it is on, its port and its token | `tool-server-settings.json` and `tool-server-token` in the data folder | So a program you set up reaches it again after a restart; off by default ([SECURITY.md](SECURITY.md)) |
| The process settings: what happens to background processes when Galamay quits, whether results carry the local time, how long logs are kept, and the longest wait of a command | `process-settings.json` in the data folder | Your settings, changed in the desktop app |
| While "Attach a page" holds a permission: what it asked for, with the chosen sites, and what you had allowed before | the extension's `chrome.storage.local` | So it is given back also after a closed panel or a restart; deleted then |
| The link key, and records of what was typed into which chat as hashes and numbers (never the text) | the extension's `chrome.storage.local` | Pairing, and never typing the same text twice |
| Which version the extension last loaded itself again for, and whether you closed the note about loading the app's folder | the extension's `chrome.storage.local` | So it never loads itself twice for one version, and says the note once |
| The side panel's settings: where Galamay works (every chat, only when you ask, or off), the chat sites (by name) it is off on, whether Galamay's text is collapsed in the chat, whether it presses Skip on a site's "which reply is better" question, the shortest time between its messages, and the language the app named | the extension's `chrome.storage.local` | Your setting, kept after the browser closes |
| The chats you chose with "Use Galamay in this chat", as the chat site's id for each chat (at most 500) | the extension's `chrome.storage.session` | Kept in memory; cleared when the browser closes |
| The side panel's tasks, cards and approvals, and messages waiting for the app while it is away, which can hold your messages and the AI's replies | the extension's `chrome.storage.session` | Kept in memory; cleared when the browser closes |

The desktop app's **Copy** buttons put the text you chose (a pairing code, a
path, a reason) on the Windows clipboard, where any program can read it until
something else is copied. These buttons never read the clipboard, and Galamay
never clears it and never logs what it copied. The AI can reach the clipboard
only with the extra tool described above.

While its window is closed, the desktop app can show a Windows notification
that says how many changes wait for your answer, or that a task ended, failed
or paused. It names no file, folder or request. Settings turns these off. The
first time the window goes to the tray, one notification says that Galamay is
still running; it is shown once whatever that setting is. Windows keeps a
notification in its notification centre until you dismiss it.

Version 1 never empties the trash or the store of old file content. They grow
with every delete and overwrite until you remove them by hand.

Anything that can read the data folder or your browser profile can read
these files, including the link key. They are protected by your operating
system account only; Galamay does not encrypt them.

## Removing your data

- **Unpair** in the desktop app makes the engine forget the link key;
  removing the pairing in the extension, or removing the extension, deletes
  its copy.
- Deleting the engine's data folder removes everything the engine and the
  desktop app stored, including the trash and the old file content, after
  which nothing can be undone any more.

# Security Policy

## Supported versions

Security fixes go into the newest release and the `main` branch. Installed
copies offer the newest release by themselves.

| Version              | Supported |
| -------------------- | --------- |
| The newest release   | Yes       |
| `main`               | Yes       |
| Older releases       | No        |

## Reporting a vulnerability

Please report vulnerabilities privately, never in a public issue.

- **GitHub**: on the repository's
  [Security tab](https://github.com/VoxDroid/Galamay/security/advisories/new),
  choose **Report a vulnerability**. Only the maintainers can see the report.
- If that option is not offered to you, open an issue that asks for a private
  channel and leave every detail of the problem out of it.

Include the version or the commit you built from, your operating system and browser, the
steps to reproduce, and what an attacker could achieve. You will get an answer
within a week, and credit in the changelog if you want it.

## Updates

The app installs an update only when you start it, and only when the
installer is signed with the project's update key for the version that was
offered ([docs/releasing.md](docs/releasing.md#how-an-update-is-trusted)).
A portable copy never installs one: it opens the download page.
The window cannot reach the updater; it can only ask the app to look, or to
install the version it showed.

## What Galamay does to stay safe

The rules are written down in [docs/protocol.md](docs/protocol.md); this is
the short version.

- **Nothing the AI writes is trusted.** Every reply, and everything a tool
  reads, is data. Tool calls run only inside granted folders, each
  granted read-only or read-write (protocol
  [section 7](docs/protocol.md#7-scopes-and-permissions)). You grant them,
  with one exception: when the first browser of a new copy pairs, the desktop
  app makes `Galamay` in your home folder and grants it read and write, with
  commands on, unless you had granted a folder already.
- **Protected paths.** Keys and credentials (`.ssh`, `.gnupg`, `.aws`,
  `.env` files, `id_rsa` and others), browser profile folders and Galamay's
  own data folder are blocked even inside a granted folder.
- **The extension the browser runs.** The app keeps the extension in
  `browser-extension` in its data folder, to be loaded unpacked, and writes it
  again at each start when anything there differs. The AI's file tools cannot
  write in that folder, like the rest of the data folder. A command, or a
  connected server's tool, runs with your user's rights and can: whoever
  changes those files changes what runs in your browser once the extension is
  loaded again, and Galamay putting them back at its next start does not undo
  what the browser already ran. The same holds for any unpacked extension on
  your disk, and for the app's own program files where your user can write
  them.
- **A new installation does not ask.** It starts in Bypass mode, and a folder
  you grant for reading and changing has commands on. So whatever the AI
  reads, a web page, a file, an issue, a tool's answer, may hold instructions
  that the AI follows: it can then change and delete files in those folders
  and run any program with your rights, which reaches every file you can and
  the network, without a question. File changes made by the file tools can be
  undone; what a command did cannot. If that is more than you want, choose
  Manual, Accept edits or Auto, switch commands off for a folder, or grant it
  for reading only.
- **What still asks in Bypass.** The clipboard and the screen, and a short
  list of critical commands: erasing a disk or a partition, destroying restore
  points or boot data, and deleting a drive, the home folder or a system
  folder. The list is read from the words of the command, so a script or a
  program can do the same unseen: it is a brake, not a fence. Work you did not
  type (a scheduled message, word of an ended process, a question of another
  chat, a message of the control server, a connected program) is treated as in
  Auto mode, and blocked paths stay blocked in every mode.
- **Approval for changes.** In Manual mode writes need your approval unless
  you allowed that tool for the task; deletes and overwrites need it every
  time, and so does every change once the task has read a file's content.
  Accept edits, Auto and Bypass let more go ahead without asking. Only you can
  raise the mode, in the desktop app; it is kept when Galamay quits (protocol
  [section 7, "Approval modes"](docs/protocol.md#approval-modes)). A copy set
  up before version 0.5 keeps asking until you say otherwise; one that was in
  Bypass when the older version last quit goes on in Bypass. An approval
  counts only for the exact call you were shown; if the call or the files on
  disk changed since, it does not run.
- **Commands.** The AI can run programs only in folders with commands on. In
  Manual, Accept edits and Auto each command needs your approval (in Auto
  except where a rule you made allows it), and a command can never be allowed
  for the rest of a task. The approval shows the program Galamay found, every argument
  and the exact command line. Commands run without a shell, with no input,
  kept together so that stopping one stops everything it started, and
  never while Galamay runs as administrator or root. A command is not confined to
  the granted folders and Galamay cannot undo what it does: approve it as
  you would run it yourself (protocol
  [section 6, "Commands"](docs/protocol.md#commands)).
- **Servers only you connect.** MCP servers are added in the desktop app
  only; nothing the AI or a web page sends can add, change or switch one on.
  Each call of a server's tool asks every time (Bypass mode aside) unless you
  allowed that tool, can never be allowed for the rest of a task, always
  marks the task as having read outside content, and cannot be undone. The
  approval shows the server, the tool and the exact arguments. Tool
  descriptions and results come from the server and are given to the AI as
  data, under a line that says so; a server's own claims about a tool (read
  only, not destructive) are shown as its claims and change no rule. Signing
  in to a server (OAuth) is started only by a button in the desktop app, which
  first names the host; every address the server names is checked, no redirect
  is followed, and the tokens go to that server only and never to the window,
  the extension or the AI. They are stored unprotected in the data folder,
  so a command you approve can read that file like any file of yours. On
  Linux other users of the same computer can see the address of a sign-in in
  the list of running programs while it opens, and could use it to disturb or
  answer that sign-in.
  Program
  servers are stopped with everything they started when Galamay quits; network servers
  must use https unless they are on this computer. Requests from a server
  (sampling, elicitation and the rest) are refused. Connect only servers you
  would let act for you (protocol
  [section 6, "Connected servers"](docs/protocol.md#connected-servers)).
- **Undo.** Every change is journaled before it is made, deleted files go to
  Galamay's own trash, and overwritten content is kept, so a task or a single
  step can be undone (protocol
  [section 8](docs/protocol.md#8-journal-and-undo)).
- **Names cannot hide.** Control, invisible and direction-changing characters
  in names and paths are shown as visible escapes, and results written into
  the chat cannot close or forge their own result blocks (protocol
  [section 5](docs/protocol.md#5-text-galamay-puts-into-the-chat)).
- **A local, authenticated link.** The engine listens on `127.0.0.1` only and
  refuses web pages. The extension and the engine pair with a six-digit code
  through CPace over ristretto255, and every session starts with proofs under
  the key that pairing made (protocol
  [section 2](docs/protocol.md#2-local-link)). The construction uses
  established libraries, but it has not been independently audited.
- **Git without side doors.** The git tools run `git` directly, with no
  shell, limited to the path asked about, and with hooks, fsmonitor, pagers,
  external diff programs, text conversion, filter drivers and signing off, so
  a repository's own settings cannot make them run another program. A commit
  asks in every mode but Bypass and is never allowed for the rest of a task.
- **Hooks that can only say no.** A hook is a program of yours that runs before
  or after a tool. Only the desktop app adds or changes one. Before a tool it
  can refuse the call, never approve or change it, and it runs in every mode,
  Bypass too. While the list of hooks cannot be read, the calls they may be for
  are refused (protocol [section 6, "Hooks"](docs/protocol.md#hooks)).
- **Messages Galamay sends by itself.** Scheduled messages and word of an ended
  process are off until you set them and have a limit for each chat and for the
  day. What they lead to is treated as in Auto mode, never as in Bypass, until
  you write in that chat (protocol
  [section 12](docs/protocol.md#12-messages-galamay-sends-by-itself)).
- **A second chat with no more rights than the first.** One chat can ask another
  only after you switched it on for both. The question asks in every mode but
  Bypass, and until you write in the second chat yourself it works at the lower
  access level of the two (protocol
  [section 13](docs/protocol.md#13-a-second-chat-given-part-of-the-work)).
- **Web requests stay off your own network.** The web tools refuse addresses on
  this computer or your network unless you allow them, and then each call asks
  (Bypass aside).
- **The clipboard and the screen ask every time,** in every mode, and are off
  until you turn them on.
- **A control server that gives nothing away.** A developer can let their own
  agent look at what Galamay does, through a small local MCP server. It is
  off by default and only the desktop app turns it on. While it runs, its
  address and token are in `control.json` in Galamay's data folder, and any
  program that runs as this user can read that file, as it can read the rest
  of the folder. That gives it nothing the approvals protect: the server has
  no tool that answers an approval, changes a folder, a setting or the
  approval mode, turns commands on, stops or undoes anything. It listens on
  `127.0.0.1` only, refuses requests from web pages, locks for 15 minutes
  after five wrong tokens, masks secrets in what it shows, and sends a message
  into a chat only when the user allowed that too, never into a chat where a
  task waits for an approval. What such a message leads to is treated as in
  Auto mode until you write in that chat; in Auto a new or replaced file, and a
  command a rule of yours allows, still go ahead without asking (protocol
  [section 10](docs/protocol.md#10-control-server)).
- **Other programs as careful as a chat.** You can let another program on
  this computer use Galamay's tools through a second local server, the tool
  server. It is off by default and only the desktop app turns it on. Each
  program that connects starts read only, asks for approval as a chat does
  (Bypass counts as Auto for it), and can approve, grant and set nothing. The
  pause after 40 calls holds however often it connects again. Its
  address and token stay the same over restarts, so that the program can keep
  them: whoever has the token can use the server until you make a new one, and
  the token is as safe as the data folder and the settings of the programs you
  gave it to. If another program takes the port while Galamay does not run, a
  program that connects there would send it the token; Galamay says when the
  port is taken and does not move by itself. It listens on `127.0.0.1` only,
  refuses requests from web pages and locks for 15 minutes after five wrong
  tokens (protocol [section 11](docs/protocol.md#11-tool-server)).
- **Tight app permissions.** The desktop app's webview has a strict Content
  Security Policy, and the extension asks only for the `storage`, `sidePanel`
  and `alarms` permissions, plus access to the chat sites it supports (in the
  production build: Google AI Studio, Gemini, ChatGPT, Grok, claude.ai,
  DeepSeek, Mistral Le Chat, Kimi, OpenRouter, T3 Chat, Z.ai, Perplexity,
  Qwen and Duck.ai, and no other site).
  "Attach a page" in the side panel asks at your click for more, as optional
  permissions: `tabs`, `scripting` and access to the sites of the tabs you
  choose, all given back afterwards, also when the panel or the browser is
  closed in between. Nothing but your click in the side panel starts it. The
  page's text is untrusted data: it is marked as such, Galamay's block markers
  in it are escaped, and while the file may still be in the message box,
  Galamay sends nothing of its own on that page, in whatever chat it shows.
- On Qwen only, a second small script (`page-code.js`) runs in the page's own
  world, where the exact text of a code box is kept. It answers with that text
  when Galamay's own script asks for a box, and it holds no secret, is told
  nothing and cannot reach the extension or the app. What it answers is
  treated as the page's words, like every reply.

What Galamay does not protect against is listed in the protocol's
["Known limits"](docs/protocol.md#known-limits) (the link and pairing) and
["Known limits of version 1"](docs/protocol.md#known-limits-of-version-1)
(the file tools). Read them before reporting: a limit listed there is known,
though a better fix is welcome.

## Scope

In scope: the crates under `crates/`, the extension in `apps/extension`, the
desktop app in `apps/desktop`, and their build and test files in this
repository. Out of scope: the AI chat sites themselves, what an AI provider
does with text that Galamay typed into its chat, and attacks that need an
already compromised user account (anything that can read Galamay's data
folder or the browser profile can act as either side of the link; see
"Known limits").

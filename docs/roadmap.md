# Roadmap

The single list of what is being built, what comes next and what waits. It is updated whenever an item
starts, lands or changes place.

Status words: `now` (being built), `next` (ordered, not started), `later` (agreed, no order yet),
`optional` (may never ship in the main app), `done`.

Order of work: A, B, then C to I in the order written, J, K. Items inside a group are in build order.

## What is not seen working yet

Marked `done` below means built and covered by the quick checks (Rust, extension and desktop unit and
integration tests) and, since then, by the window and browser suites. What was not used on a live chat
site yet is listed here and under B.

Not seen working outside tests:

- Firefox on the chat sites besides Gemini (a real Firefox goes the whole way on a mock chat in every CI run).
- The real clipboard, screen capture and system information (tests use stand-ins).
- A fetch over https (the tests use plain http).
- Attaching an image or a file on Gemini, Grok, Kimi, OpenRouter, Perplexity, Z.ai and Duck.ai.
- The resend after a speed limit on DeepSeek and OpenRouter.
- Gemini's Chat and Task switch in a chat that already has messages.

Known gaps:

- Some tests for links that lead out of a folder are skipped where the system cannot make a link.

## A. Fixes from live use

Built and tested; each still needs the user's own try on the real site (see B).

| Item | Status |
| --- | --- |
| Gemini: results are typed but not sent | done |
| Grok: the first message of a new chat is not collapsed | done |
| A message sent while a call runs pauses the task | done |
| Live line on the page, the chip and the side panel; a paused task says why | done |
| Stop one long call without ending the task | done |
| Progress reported by tool servers is shown | done |
| Tool servers and commands start without a console window | done |
| Site name and chat title in Status, Approvals, History and Processes; History filter by site | done |
| Pairing screen: the browser, its version, pairing and connection times, a name given by the user | done |
| The AI's task list shown per chat | done |
| Tool servers: one-choice buttons, clearer message when the program is not a full path | done |
| Processes: "stops in" wording for a running time limit | done |

## B. To confirm on real sites

| Item | Status |
| --- | --- |
| Deep test of each site's adapter through the control server, with a stress run (ten files one step at a time, a 600-line read, five calls in one reply, an exact copy, an edit and its undo). Passed in full on 2026-12-15: Gemini (Chat and Task), AI Studio, T3 Chat, Claude. Stopped by the site's own limit, which Galamay now reports: DeepSeek, Kimi, Mistral, OpenRouter (free models). On 2026-12-25 ChatGPT did the ten steps and Grok five of them, until each site's limit | done |
| Gemini's agent design, now called Task: built on 2026-12-15. On 2026-12-25 the site drew it with the elements of a normal chat; the mode, a question Gemini asks in it and its extra step for Stop are known. A reading task and a command went through. How it asks for a permission there was not seen. Galamay never answers that card | done |
| A site's own stop is named on the chip and in the side panel ("needs you" and why): a bot check, a dialog, a message limit, signed out | done |
| Limit notices read by their words: Mistral, DeepSeek, OpenRouter; Kimi's dialog; T3 Chat's bot check. English wording only | done |
| DeepSeek and Kimi: the new notices seen on the live site | next |
| ChatGPT: the notice of a full chat, "Chat memory full" (read live on 2026-12-25) | done |
| Gemini's Chat and Task switch pressed when an agent asks for a mode (a control tool, a wire field) | done |
| A send taken in a hidden tab answers "sent, waiting for the tab" to a control client, not "not sent" | done |
| The app says when a chat waits because its tab is hidden (a wire field) | done |
| ChatGPT: the page can hold two message boxes; on 2026-12-23 the one in use was found on the live page | done |
| ChatGPT: Skip pressed on the 'which reply is better' card, seen on the live site | next |
| A table in a reply is read row by row, with its empty cells (on 2026-12-22 Qwen's came apart; put right, and seen right in a real chat the same day) | done |
| The status chip's place checked on each site (moved below the header on AI Studio). Looked at on 2026-12-22 on eleven sites; on Kimi's start page it touched the site's plan button, and on Duck.ai the line about the daily limit: since 2026-12-23 it moves below them | done |
| A command, a background server and stop, on Qwen on 2026-12-22 | done |
| A command that fails, and one that reaches its time limit (both seen on Grok on 2026-12-23) | done |
| Blender through a tool server: a scene from a script and a picture of it that the AI read, on ChatGPT on 2026-12-25 | done |
| Attachments: a picture and a text file read back by the AI on ChatGPT, Claude, AI Studio, Mistral, DeepSeek and Qwen on 2026-12-25. T3 Chat offers no way in for a file | done |
| Attachments on Gemini, Grok, Kimi, OpenRouter, Perplexity, Z.ai and Duck.ai | next |
| Chat title trimming on Claude and Mistral, also DeepSeek and Grok (2026-12-22) | done |
| Chat title trimming on AI Studio (its list of chats asks for access to Google Drive) | next |
| Two chats on two sites at once: DeepSeek and Qwen on 2026-12-22 | done |
| A second chat asked for help, and its answer read word for word: two chats on Qwen on 2026-12-22 | done |
| "Attach a page" in a real browser: Brave with Qwen on 2026-12-22 | done |
| Gemini and AI Studio: results sent in a brand-new chat | done |
| Grok: the first message folds into the chip | done |
| Stop a task while its command runs, on a real chat (Gemini, 2026-12-25) | done |
| Stop one command while the task goes on, on a real chat (ChatGPT, 2026-12-25) | done |
| A reply that ends while its page is reloaded is picked up again: Galamay waits for it and then takes it for an old one. It must be sure that it is the reply to the message it sent, and that no call runs twice | next |
| Roblox Studio as a tool server: a part from a script and a picture of it that the AI read, on Mistral on 2026-12-25 | done |

## C. File tools

| Item | Status |
| --- | --- |
| Guard: refuse an edit when the file changed since the AI read it | done |
| Guard: two chats changing the same file | done |
| Read images and PDFs | done |
| The AI attaches a file to the chat | done |
| Long results as an attached file (setting, off by default) | done |
| Folder notes shown at the start of a new chat | done |
| Edit by unified diff patch | done |
| Watch a file or folder for changes | done |
| Notebook editing | done |

## D. Commands and processes

| Item | Status |
| --- | --- |
| Auto mode allow-list by program and arguments | done |
| Restart a process | done |
| Time left shown for a foreground command | done |
| Command risk classes: safe, caution, dangerous. A dangerous command asks in every mode except Bypass (decided 2026-12-16) | done |
| List and stop by port | done |
| Input typed into a running process | done |
| Terminal sessions that keep their folder and environment | done |
| Shell choice for a terminal | done |

## E. Control and safety

| Item | Status |
| --- | --- |
| Browser details sent only after the connection is proven | done |
| Secret masking in results | done |
| Folder names compared in their full form, so a short 8.3 name matches its folder | done |
| Per-site result size | done |
| Access level per chat: read only, read and write, full | done |
| Plan mode | done |
| Tool picker per chat | done |
| Lockout after repeated wrong pairing codes | done |

## F. Other tools

| Item | Status |
| --- | --- |
| Web fetch and HTTP requests, local addresses guarded | done |
| Screenshot of the screen, or of a window on Windows | done |
| Web search: no API key, through DuckDuckGo's results page or your own SearXNG instance, asked about like a page read. Its reader was tried on one real DuckDuckGo page (2026-12-22); not yet used in the app itself or with a real SearXNG instance | done |
| System information | done |
| SQLite read-only queries | done |
| Clipboard read and write, asks every time | done |
| Commands of the user's own, called by name with values the AI fills in; made only in the app, approved like any command (a script of several steps is such a command) | done |
| Code navigation: an outline of a file or folder, and where a name is defined, for the common languages (by patterns, not a parser) | done |
| Attach open tabs or a page capture to the chat: "Attach a page" in the side panel, used by the user only, puts the text of up to 5 chosen tabs that is visible as far as Galamay can tell into the message box as a text file, with optional permissions given back afterwards. Galamay sends nothing of its own on that page while the file may still be in the box. Text only, no pictures of pages. The text is not masked. Tried on one real site (Brave with Qwen, 2026-12-22) | done |
| Scheduled runs: messages the user sets in the app, into a chat that is already open. Tested against the engine with a stand-in extension and a moved clock; not yet tried with a real chat site, a chat in a background tab, a real sleep of the computer or a real change to summer time | done |
| Browser automation and DevTools (own switch, off by default) | later |
| Desktop control with screen reading (own switch, off by default) | later |

## G. Tool servers

| Item | Status |
| --- | --- |
| Allow, ask or block per server | done |
| Resources and prompts, as tools of their server | done |
| Ready-made connections with their steps: Blender, Roblox Studio, a web browser, Chrome DevTools, documents, programming guides, GitHub, Figma. The first six connected for real on 2026-12-16; GitHub (needs a token) and Figma were not tried | done |
| SSE transport (the older HTTP with server-sent events) | done |
| OAuth sign-in to remote servers (a "Sign in" button on the server; PKCE, tokens kept in the data folder). Tried against local stand-in servers only, not a real service or browser. No client ID metadata documents, no extra scopes after a 403 | done |
| WebSocket transport (`ws://` or `wss://`, sub-protocol `mcp`, same checks as HTTP). Tried against a local stand-in server only, not a real server and not over `wss` | done |
| Control server for other agents: read chats, tasks and site checks, and send a message into a chat; local only, off by default, can never approve, grant or change the mode | done |
| Galamay's file and command tools offered as a tool server to other clients: a local MCP server, off by default, with the folders, approvals, History and undo of a chat; a program starts read only. Tried with a test client only, not with a real editor or agent | done |

## H. Working style

| Item | Status |
| --- | --- |
| Project instruction files | done |
| Skills | done |
| Editable instructions and a prompt library, with prompts put in from the side panel | done |
| Slash shortcuts: `/name` at the start of a message sends a saved prompt (on a mock chat; a site's own menu for `/` is not tried yet) | done |
| Hand a long chat off to a new one, and go on there: the prompts `handoff` and `resume`, over a folder's notes | done |
| Roles: an access level, the tools that are off and a few words for the AI under one name, given to a chat in one step | done |
| Git worktree per task: `git.worktree_add` makes a branch `galamay/<name>` with its own copy under `.galamay/worktrees`, and `git.worktree_remove` takes a clean one away, keeping the branch. A repository with Git LFS or another checkout filter, a submodule and a partial clone are refused | done (tested with real git in temporary folders on Windows; not tried in a real chat, on Linux or macOS, or with a large repository) |
| Hooks: the user's own script before or after a tool (made only in the app, under Settings, Skills; a folder limit goes by the paths a call names, so it does not cover what a command reaches by itself; other chats wait while a hook runs before a call; tested on Windows against a mock chat, not yet on Linux or macOS, on a real chat site, or by hand in the running app) | done |
| A second chat given part of the work: `chat.ask` and `chat.answer`, switched on per chat in the app only, one level deep, with the second chat held to the lower access level until the user writes there. Tested against the engine with a stand-in extension, and by hand with two Qwen chats on 2026-12-22 | done |
| Model switch awareness: the chosen model shown with the chat, in History and in the side panel, a note when it changes while a task runs, and an optional pause. Read only. On ten sites; ChatGPT, DeepSeek, OpenRouter and Perplexity showed no name. The name was seen in real chats; a change of model was tested on small page samples only | done |

## I. Sites and reach

| Item | Status |
| --- | --- |
| Firefox build (add-on id `galamay@voxdroid`), checked in a real Firefox: pairing, the instructions, an approval, a result after Firefox stopped the idle background page | done |
| Firefox used on the real chat sites | next |
| Firefox release: the release workflow sends the build to Mozilla for signing and publishes the signed file (every release so far was signed) | done |
| Site-change detection and a health check | done |
| The site check confirmed on each real site (Gemini and AI Studio done; an empty chat no longer warns) | now |
| Work in a background tab: a site that does nothing until its tab is shown no longer pauses the task; the message goes out once when the tab is shown. Seen live on Qwen and Z.ai. Both also stop drawing a reply there, so it is read once the tab is shown; other sites were not checked for that. Galamay does not keep a site awake | done |
| A slower default pace on sites that refuse fast sends (DeepSeek, Kimi, T3 Chat), and a resend after a short speed limit | done |
| Desktop app: a list of the supported sites, each with its state and a button that opens a new chat in the browser | done |
| Much shorter instructions for the AI (about 5,500 characters, with `galamay.help` for the rest) | done |
| Qwen, Z.ai, Perplexity | done (built from recordings of the real pages of 2026-12-22 and tested with stand-ins; a first task went through on each of them; the long test on 2026-12-23 ran until the site's own limit on Perplexity and Z.ai, and passed on Qwen, where the read of a long file first stopped at a long result and went through after a correction. Qwen's code is read before the site redraws it as an editor, and a reply with a box that was not read whole is not passed on) |
| Duck.ai (built from a recording; first tasks went through on 2026-12-22; the long test on 2026-12-23 ran until the site's daily limit. The AI there tends to call the site's own web search instead of Galamay, so its instructions have a line about it; its Stop button is found by its English label only, so in another language no reply is passed on) | done |
| Copilot, Meta AI, Arena, Kagi (on 2026-12-22 the last three asked the user to sign in first; Kagi is a paid service) | later |
| Public compatibility table: each site, how far it was tested and what is known not to work (`docs/providers.md`, short in the README) | done |
| Fourteen languages besides English, for the window, the side panel and the chip (translated by a computer, not checked by native speakers; Filipino seen in the running app) | done |
| Languages written from right to left, such as Arabic, and others such as Hindi (layout and fonts first) | later |

## J. Unattended work

| Item | Status |
| --- | --- |
| "Tell the AI" button on a process, with the user's words or a request to look at it | done |
| Updates while the user is away: off by default, switched on only in the app, capped, never in Bypass. Tested with real processes and a stand-in extension; not yet tried with a real chat site, a chat in a background tab or an unattended computer | done |

## K. Polish and release

| Item | Status |
| --- | --- |
| Protocol document brought up to date with the newest fields | done |
| Licence review of third-party libraries (done for everything that ships; two packages used only for development are still listed under "Needs a decision") | done |
| A new window: own title bar, five places, the arm that holds up what waits, a Look page with a simple mode | done |
| Setup program, MSI and portable zip for Windows | done |
| A page in the app on how to use Galamay | done |
| First-run self-check | done |
| Release by tag: a version tag runs the checks, builds the installers, the portable zip and both extensions, and publishes them on GitHub Releases | done |
| Automatic updates of the app from GitHub Releases, each update signed with our own key and checked before it installs | done |
| Comparison document checked and published | later |
| CI on every push, when the repository is public | done |
| Linux: deb, rpm and AppImage, tried on Ubuntu's GNOME desktop and on Fedora | done |
| macOS: one disk image for both processors, built, tested and started by GitHub | done |
| macOS used by a person for a day's work, and what that shows put right | next |
| Screenshots for the AI on Linux and macOS: the whole screen, by the system's own programs (a window only on Windows). Written and tested with stand-ins; not yet tried on a real Linux or macOS desktop | done |
| `npx` install route | later |
| Chrome Web Store and Firefox add-on listing, code signing (the only items with a fee) | later |

## Optional, outside the main app

| Item | Status |
| --- | --- |
| Remote access from a phone or a hosted chat. It would open the computer to the internet, which the main app never does. If built, it is a separate module the user installs on purpose. | optional |

## Done

Approval modes; folder grants, journal and undo; file tools (list, read, find, search, tree, count, hash,
edit, write, append, replace, diff, restore, copy, move, delete, zip, unzip); commands and background
processes with logs, time limits and a Processes screen; tool servers over stdio, HTTP (streamable and SSE) and WebSocket with
per-tool switches; git status, diff, log and commit; task lists; folder notes; content shown in approvals;
attachments from results; About and Help; pacing per site; fourteen supported sites.

# Galamay — Concept v2

This is a historical concept document, kept for reference. It does not describe the code; `docs/protocol.md` is the contract.

Dec 8, 2026 · @vox

## What it is

Galamay is a lightweight desktop app (Tauri 2, Rust, Svelte 5) that lets the web AI chats you already use, free or paid (Google AI Studio, Gemini, ChatGPT, Claude, DeepSeek, Qwen, Kimi, Grok, Copilot and more), actually do things on your computer. You chat in the provider's normal web interface inside the app. When the AI asks for a tool, the app runs it locally, checks permissions, keeps a record so you can undo it, and sends the result back so the AI can keep going.

The desktop app is the whole product and works fully on its own. An optional Remote add-on, off by default, lets you drive it from an Android app and run work on other machines through a headless node service (a home server, a VPS, a lab PC), connected over your local network, tailnet, SSH or an account relay.

The AI does the thinking. The app supplies the hands, the guardrails and the undo button.

## The gap

Web AI chats can't reach your files, apps or self-hosted tools on their own. Several projects bridge part of that gap, but none found so far combines free web pools, several providers, undo and control from a phone (checked December 2026).

| Option | Examples | What it does | What it misses |
| --- | --- | --- | --- |
| Official MCP routes | ChatGPT developer mode and Secure MCP Tunnel, ChatGPT and Claude desktop apps | Sanctioned local and remote tools inside one provider | One provider at a time; developer setup (tunnels, API keys, developer mode) most users won't do |
| Desktop bridges | [Nexus](https://github.com/ysunyang979-sys/Nexus-Web-ChatGPT), [ChatGPT Local Bridge](https://github.com/azuremgd/chatgpt-local-bridge), [Local MCP](https://www.npmjs.com/package/local-mcp) | Desktop apps that connect ChatGPT web (and some Claude.ai) to local tools | Built on official tunnels that need platform setup; mostly one provider; no undo, phone controller or cross-provider memory on their public pages |
| Browser extensions | [MCP SuperAssistant](https://addons.mozilla.org/en-US/firefox/addon/mcp-superassistant) | Adds MCP tools to many web chats, including AI Studio and DeepSeek | Browser-only; no undo, multi-machine control or memory that survives caps |
| Web chat automation | [Project Golem](https://github.com/Arvincreator/project-golem), [chatgpt-use](https://github.com/leeguooooo/chatgpt-use) | Drives a web chat with code to use its free or subscription pool | One provider each, developer-oriented |
| API-based agents | Codex, Claude Code, Antigravity | Real function calling | Separate API billing or plan limits for agent use |

The space left over: one easy desktop app that puts the free web pools to work across providers, makes every action reversible, runs on any of your machines and can be driven from a phone.

## The core idea: free web pools

Galamay is built to get the most out of the free and consumer web chats people already have. The web pools are far more generous than the free API tiers or the agent features gated behind higher plans, and they come with top models and big context windows. Users don't need API keys, a GPU or a local model. They sign in, and that chat becomes the agent's brain.

| Web surface | Why it matters | Adapter notes |
| --- | --- | --- |
| Google AI Studio (playground) | Very generous free use of top Gemini models with large context; far more than the free API tier | Has a model picker and a System Instructions box, so harness instructions go there once instead of into every message. Start here for the first prototype |
| Gemini app | Free Gemini access for anyone with a Google account | Standard chat adapter |
| ChatGPT (Free, Go, Plus) | The chat most people already use | From December 2026, Plus, Pro and Business chats share limits with Codex, except Instant chats; route routine steps to Instant where possible |
| Claude.ai | Strong at long, careful tasks | The free plan's limits are tight, so it works best as a handoff target |
| DeepSeek chat | Free, strong reasoning; reviewers rate it among the most generous free chats | Watch for "server busy" replies; retry with backoff |
| Qwen Chat | Free and reported as having no daily message cap | China-hosted; show the data notice before sending local files |
| Kimi chat | Free, very long context | Good for big files and long logs |
| Z.ai (GLM) | Free web chat on Z.ai's GLM models | China-founded, Singapore-based; same data notice as Qwen |
| Meta AI | Free, near-unlimited everyday chat; reported to work without an account on meta.ai | Not available in every region; no-account sessions may hit captchas sooner |
| Microsoft Copilot | Free with a Microsoft account; many Windows users already have it | Standard chat adapter; best features sit behind work accounts |
| Grok | Free tier with live X and web search | Tight free cap (about 10 prompts per 2 hours reported), so use it as a handoff or for live-news steps |
| Mistral Le Chat | Free, EU-hosted, privacy-minded | About 25 messages a day reported on the free plan; handoff target |
| Perplexity | Practically unlimited basic searches with citations | A research helper for steps that need fresh web info, not the main brain |
| Duck.ai | Free, no account, several models (Claude Haiku, GPT minis, Mistral Small, gpt-oss), IP stripped and history kept locally | Mid-tier models and an unpublished daily cap; good for no-sign-in demos and privacy-first users |

Limits above are as reported in December 2026 reviews and change often; the pool meter tracks real usage per user. Providers with no account needed (Meta AI, Qwen, Duck.ai, Z.ai where allowed) make the onboarding demo work before the user signs in anywhere.

How Galamay stretches the pools:

- Spread work across every provider the user has signed into. When one hits its cap, the task moves to the next one with its memory intact.
- Keep each message small: summarized results, only the tools that matter, several tool calls per reply.
- Use the provider's own fields where they exist (AI Studio's system instructions) so the harness doesn't repeat itself.
- Show the user which pools they have and how close each is to its limit.

All of this stays within each user's own accounts. Galamay never shares, pools or rotates accounts between people.

## How a task runs

Example: "Organize my Downloads folder by file type."

1. The harness adds a short instruction block to the chat: which tools exist for this task, how to request them, and any project notes that apply.
2. The AI replies with one or more structured tool requests, batched where possible.
3. The adapter spots the requests in the reply and the harness parses them.
4. The permission layer checks scope. For batch or risky actions it shows a preview ("these 214 files move here") and asks once.
5. The tool runtime executes the requests and writes every change to the undo journal.
6. Results go back into the chat, summarized if they're large.
7. The AI reads the results and either requests more tools (back to step 2) or reports that it's done.
8. The task shows up in history with a one-click undo.

## Real-world scenarios

**Fixing a client bug from the phone (Remote add-on).** You're out and a client messages you that the login page is broken. On the Android remote you type "pull the latest on the client repo, run the tests, tell me what fails." The PC runs `git pull` and `npm test`, and ChatGPT reads the output and points at a broken env variable in one config file. It proposes a one-line fix, and you approve the edit from your phone. The journal keeps the old version in case the fix is wrong.

**Prepping Roblox shirt uploads.** You have 60 exported PNGs with names like `final_v3 (2).png`. You ask Claude to resize them to the 585×559 shirt template, rename them by collection, and sort them into folders. Before anything runs, the app shows a preview of every rename and move. You spot that one collection name is wrong, fix it in chat, then approve. If you still don't like the result, one undo puts everything back.

**Hitting the message cap halfway.** You're pulling totals from 50 PDF receipts into a CSV for taxes. ChatGPT hits its message limit at receipt 31. Because the task state lives in the app (goal, files done, CSV so far), you switch to Gemini, and it picks up at receipt 32 instead of starting over.

**Checking the home server from bed (Remote add-on).** Your self-hosted Jellyfin stopped loading. From the phone you ask what's wrong. The server runs a headless node, so the AI checks the container status right there, finds the container crashed after running out of disk, and asks to clear old logs and restart it. Both actions are flagged as risky, so each needs a tap to approve.

**A trap that doesn't spring.** You ask the AI to summarize a GitHub repo you cloned. Its README hides text formatted like a tool call that says to delete your Documents folder, and the AI repeats it in its reply. The harness blocks it. Reading the README marked the task as tainted, so any delete now needs approval, and the Documents folder isn't in scope for this task anyway. The activity log shows the blocked request so you can see what happened.

## Architecture

&#91;embedded content: architecture · controller and node\]

The AI never touches a machine directly. Every request goes from the chat through the harness to a node, where permissions are checked and the change is logged in the journal before any tool runs. The controller and node can be the same desktop app or two different machines.

## Core components

**Desktop shell.** Tauri 2 + Rust + Svelte 5. It embeds the provider web UIs with persistent sign-ins and manages providers, tools, permissions and history in one place. It stays small by keeping heavy runtimes optional.

**Provider adapters.** Each adapter is a thin input/output pipe with the same contract for every provider:

```
send(text, files)   type into the composer, attach files, press send
onStream(chunk)     follow the reply as it is written
onDone(message)     the final reply as markdown (from the copy button's output where possible)
state()             signed in | busy | error | message cap | captcha | needs user
locate(blockId)     where an original element sits on the page, for see-through windows
newChat(), stop()
```

Adapters don't style anything. All the visuals live in the app's own interface (next section). DOM selectors come from a remote config, so a provider redesign gets fixed in minutes. Each adapter runs a health check and says plainly when it can't find the composer or misses a reply.

**Harness.** Builds the instruction block, chooses which tools to expose for the current task (not all 50), parses requests, runs the loop, enforces step limits and a stop button, and keeps the task state: goal, steps done, files touched. That state belongs to the app, not to the chat.

**Tool runtime.**

- Built in, written in Rust, no setup: filesystem, shell, clipboard, screenshots, notifications.
- One-click installs from a curated list: Node and Python MCP servers, with the runtime downloaded only when needed.
- Bring your own: any MCP server, local stdio or remote.

**Permissions and journal.** Folder scopes per tool, read-only mode by default, approval prompts for risky actions, batched previews for bulk ones. Every write, move, rename and delete is logged with enough information to reverse it. Deletes go to an app-managed trash first. Credentials are stored in the OS keychain.

**Vision.** The AI only sees what gets attached to the chat, so the app uses tiers. First, local metadata sent as text (dimensions, colors, brightness, transparency). If the AI needs to actually see, the app uploads a contact sheet: one numbered grid image instead of many uploads. The AI can then ask for full-size images of specific items. A local vision model that writes captions is an optional add-on for privacy or when uploads aren't allowed. The same tiers apply to screenshots of apps like Blender.

## Interface: layered view

The app's own chat interface sits as a layer on top of the live provider page, instead of hiding that page or restyling it. The user sees one consistent interface across providers, while the real page underneath stays fully loaded and visible to the browser engine.

&#91;embedded content: layered view · two webviews, one see-through window\]

Everything the app can draw itself sits on top. Anything it can't shows through from the real page underneath, at the same spot.

**Two stacked webviews, not one.** The provider page loads in the bottom webview. The app's interface runs in a separate, transparent webview on top, with its own origin. It is never injected into the provider's page, because anything drawn inside the provider's page can be read by that page's own scripts and analytics, and the interface shows local file contents, diffs and outputs the provider was never sent. Only what the AI actually needs is typed into the composer underneath. (Tauri 2's multi-webview support and transparent webviews need to be confirmed per platform during the feasibility spike. Android may need a native layout with the app's view stacked over the provider WebView.)

**Three modes, switched automatically or by hand:**

| Mode | What the user sees | When |
| --- | --- | --- |
| Unified | Only the app's interface: native messages, tool cards, diffs, terminal output, thumbnails, approve and undo buttons, its own composer | Default |
| See-through | The app's interface with transparent windows cut into it, so specific original provider elements show through at their real position | A reply contains something the app doesn't render itself: generated images, canvas, web-search citations, interactive widgets |
| Original | The top layer slides away and the real provider page is fully usable | Sign-in, captcha, rate-limit banners, model picker, errors, or the user taps "Show original" |

**How see-through windows work.** When the adapter finds a block the app can't render natively, it reports the block's position with `locate()`. The app leaves a matching transparent hole in that message, and scrolls the provider page underneath so the real element lines up with the hole. Clicks inside the hole go to the provider page, so its own buttons (download image, open canvas) keep working. If the element can't be lined up (virtualized list, page still loading), the hole shows a placeholder with an "Open in original" button.

**What the app renders itself:** text and markdown, code with highlighting, tables, LaTeX, and every tool call and result as a card. A card has the tool's icon, which node it runs on, a one-line summary of the arguments, a status chip (waiting, needs approval, running, done, failed, blocked), an output view by type (colored diff, terminal with colors, thumbnail grid, before/after list, plain-language error), inline approve, deny and undo, and "View raw" to see the exact text exchanged with the AI.

**Telling messages apart.** Messages the app sends (tool results, checkpoints, instructions) carry a short hidden marker, so the interface shows them as result cards instead of user bubbles. Only what the user actually typed appears as their message. Hidden text still counts toward the chat's context, so summarizing results is still what keeps the context small.

**Why this beats both alternatives.** Restyling the provider's page fights its React re-renders, has to be redone per provider, and leaks local data into the provider's page. Fully hiding the page gets throttled by the browser, blocks the user at the first captcha, and loses every feature the app doesn't support yet. The layered view keeps the page alive and reachable, keeps local data in the app's own origin, and lets the interface fall back to the original one element at a time instead of all at once.

On Android the same interface is the controller app: the provider page runs underneath it, and the modes work the same way.

## Memory and long-running tasks

The provider forgets between chats; the app doesn't. The journal of what changed becomes the agent's memory, in two layers.

**Task ledger (short-term).** A compact running record of one task, built from journal facts first and the AI's summaries second, so it can't drift from what actually happened:

```
Goal: prep shirt drop in D:/Roblox/Shirts
Done: 24 resized -> neon(9) y2k(8) cozy(7); descriptions.txt written
Decided: cozy_hoodie_dark goes in cozy (user corrected)
Open: flatten y2k folder
Files: see journal task #142
```

**Project memory (long-term).** Facts that hold across tasks, kept per folder or project, like a CLAUDE.md for normal users: "collections are neon, y2k, cozy", "never touch \_archive". Only the notes that match the current task get injected.

Rules for memory:

- Only the user, or the AI with the user's approval, can write to project memory. Nothing read from a file or web page gets saved on its own.
- Every note shows where it came from and when, and the user can edit or delete it.
- The current instruction beats memory. When they conflict, the app follows the instruction and offers to update the note.
- Large outputs stay in files. The ledger points to them, and the AI reads them on demand.
- Memory stays on the device, can be wiped in one click, and is never synced through the relay unencrypted.

**How long tasks keep going.** Work runs in resumable chunks, not one endless chat:

1. After about 15–20 tool steps, or when replies get slow or start forgetting things, the app saves a checkpoint: ledger, journal position, pending queue.
2. It opens a fresh chat seeded with the checkpoint, the relevant project notes and the tool instructions.
3. Before continuing, it re-checks the real state on disk, since files may have changed while the task was paused.
4. If the message cap hits, the user picks the default: wait and auto-resume when the limit resets, or hand off to another provider.
5. Long tool runs (renders, builds) run in the background and cost no messages; only the result goes back.
6. Event rules ("when a PNG lands here, resize it") get set up once with the AI and then run locally without it. The AI is only called when a case doesn't fit the rule.

The pitch is "long tasks in resumable chunks", not "a 24/7 autonomous agent".

## Optional add-on: Remote (phone, CLI, headless nodes)

Everything in this section is optional and off by default. The desktop app already contains both roles below, so a desktop-only user never installs, configures or sees any of it. The Remote add-on covers:

- The Android controller app
- The headless node service and its `galamay` CLI
- Remote connections: local network, tailnet, SSH and the account relay (the relay needs a backend, so it ships last)
- Multi-node tasks, such as copying between your PC and a server
- Phone approvals, notifications and Wake-on-LAN

The app splits into two roles that can live on different machines.

- **Controller:** where you chat. It runs the provider's web UI, the adapter and the harness loop. Controllers are the desktop app and the Android app.
- **Node:** where work happens. It runs the tool runtime, permissions, journal and undo. Every desktop app includes a node. Any other machine (a home server, VPS, Raspberry Pi, lab PC) can run a **headless node**: a background service with a CLI and no GUI.

So from your phone you can chat with ChatGPT and have the work run on your PC, your server, or several machines. Permissions and the journal are always enforced on the node, never on the controller. A compromised or buggy controller can't go beyond what the node allows.

The chat always runs on a controller, never on a headless node. Running provider web UIs in a headless browser on a server looks exactly like a bot, and the session would sit on a machine you might not trust. On Android the provider's web UI runs in the app's own webview. Nothing is injected into the provider's official apps, but mobile sign-in has to be tested just like on desktop.

**Headless node CLI (draft):**

```
galamay node install            # install as a service (systemd / Windows service / launchd)
galamay node pair               # prints a QR code in the terminal for the phone or desktop to scan
galamay scope add /srv/media --write   # grant a folder
galamay scope list
galamay status                  # running tasks, paired controllers, health
galamay logs --follow           # activity log
galamay history                 # past tasks on this node
galamay undo <task-id> [--step n]
galamay devices revoke <device-id>
galamay node pause              # stop accepting new tool calls
```

The service runs as its own unprivileged user, never as root or admin by default. Anything that needs elevation must be granted explicitly per command pattern.

A single task can target more than one node ("copy the renders from my PC to the server"). Every tool call names its node, the preview groups changes by node, and each node keeps its own journal. Cross-node undo restores each side separately and reports any side that can't be restored.

Controllers reach nodes over any of these connections:

| Connection | Good for | Trade-off |
| --- | --- | --- |
| Local network | Same Wi-Fi, lowest latency | Only works at home |
| Tailnet (Tailscale or similar) | Private access from anywhere, no open ports | User has to set up the tailnet |
| SSH | Power users who already have access set up | Most setup, least friendly |
| Account relay | "Just sign in" and it works | Needs a backend you run and pay for |

Security rules for every connection type:

- Pair with a QR code shown on the desktop; nothing connects without it.
- End-to-end encryption, so even the relay can't read the traffic.
- A device list on the desktop with one-tap revoke.
- Risky actions still need an approval, which pops up on the phone.
- Optional desktop setting: "phone can only run read-only tools."

## What makes it different

The free web pools are the fuel. What makes Galamay worth installing is that it's safe enough to let the AI touch your files, works across providers, and works from anywhere.

- **Undo and file history.** Every task can be rolled back in one click, and files keep versions. This is the main reason someone picks this over an extension.
- **Preview before running.** Bulk actions show a plan and need a single approval, which avoids approval fatigue.
- **Tools with zero setup.** The core tools are built in and the rest install in one click. No terminal, no proxy.
- **Switching providers mid-task.** Task state lives in the app, so if ChatGPT hits its message cap, you can continue the same task in Claude or Gemini. The same memory lets long tasks resume in fresh chats, and project notes carry over to every new task.
- **Fewer messages per task.** Batched tool calls, only the tools that are relevant, and large outputs summarized. A 20-step task shouldn't burn 20+ messages.
- **Saved workflows.** "Clean Downloads every Friday" runs again with one click.
- **Phone remote.** Optional add-on: start, watch and approve tasks from Android, on your PC or any machine running the headless node.
- **A real desktop app.** Global hotkey, tray icon, notifications when a task finishes, drag files in as context.

## Risks and how we handle them

| Risk | Why it matters | Plan |
| --- | --- | --- |
| Provider terms of service | Consumer terms commonly restrict automated or programmatic use outside official APIs; OpenAI's terms say so explicitly. The user's own account is what's at risk | Read each provider's current terms before launch. Clear opt-in warning, human-like pacing, and never market it as a way around API pricing. Optional API-key mode for anyone who wants a fully sanctioned route |
| Free pools shrink or change | Providers change free and plan limits often. In December 2026 ChatGPT Plus, Pro and Business chats began sharing limits with Codex (Instant chats exempt) | Multi-provider by design, a pool meter, and per-provider routing rules that can be updated remotely |
| UI changes break adapters | Every provider redesign can break detection or input | Remote selector config, health checks, clear error messages |
| Sign-in inside embedded webviews | Google may block sign-in from embedded webviews, which would affect Gemini and AI Studio | Test on day one. Fallback: sign in through the system browser and import the session, or drive a real browser window |
| Message caps | Each tool round trip uses up a message | Batch calls, trim tool lists, summarize outputs, hand off to another provider |
| Free-tier data use | Free tiers may use conversations to improve models; this is reported for AI Studio's free tier outside the EU, UK and Switzerland | A notice per provider before local file contents are sent, the sensitive-path denylist, and an option to keep a provider for non-sensitive work only |
| Prompt injection | Text the AI reads (web pages, files) can contain fake tool calls | Treat all model output as untrusted. Mark a task as tainted once it reads outside content, so risky actions need approval. Scope permissions, keep undo |
| Phone bridge abuse | A remote that can run shell commands is a big attack surface | QR pairing, end-to-end encryption, device revoke, approvals on the phone |
| Bundled server upkeep | Security bugs in bundled servers become this app's bugs | Keep the built-in set small and in Rust, make the rest opt-in, auto-update them |

This is not legal advice. The terms-of-service row needs a real read of each provider's current terms, not just this summary.

## Known limitations

This is a chat-based harness, not a native agent, so some limits are built in. The goal is to work around them, not hide them.

| Limitation | Why it happens | Workaround |
| --- | --- | --- |
| The app can't manage the context | Native agents can drop old tool output, compact history and read files on demand. Here every tool result is a visible chat message, so the conversation only grows | Summarize large results before sending them, store raw output in files, and start a fresh chat from the saved task state when a long task gets heavy |
| No native tool channel | The model sees tools as plain-text instructions, not as real function definitions, so it can get the request format wrong | Strict, simple request format, a parser that tolerates small mistakes, a clear correction message when parsing fails |
| Every tool call costs a message | Each round trip is a full turn on a consumer plan with message caps | Batch calls, expose only the relevant tools, hand off to another provider |
| Seeing images and the screen | The AI only sees text and files that were attached, so it can't look at local images by itself | Local metadata first, a contact sheet (one grid image) when vision is needed, optional local vision model for captions |
| Slower than API agents | The app has to wait for streamed replies to finish and type results back in through the UI | Reliable end-of-reply detection, keep small tasks local without the AI |
| Target machine has to be on | All work runs on a node. The phone is only a controller | Run a headless node on an always-on machine; Wake-on-LAN for desktops |

For long, heavy tasks (big refactors, hundreds of files), an API-based agent is still the better tool. This app fits everyday tasks of up to a few dozen steps.

## Edge cases

Every case below follows five rules:

1. **Fail closed.** When unsure, pause and ask. Never guess, and never treat a timeout as approval.
2. **Never overwrite silently.** Every change is journaled, or it's marked irreversible before approval.
3. **The user wins.** A user message, edit or cancel always beats the loop, memory and the AI.
4. **Verify before acting.** Re-check real state (file hashes, the chat's DOM, the session) right before each step, not only when it was planned.
5. **Tell the user what happened.** Every pause, block and failure shows up in the activity log with a plain-language reason.

### Provider and adapter

| Case | Handling |
| --- | --- |
| Provider changes its UI mid-task | Health check fails, so the task pauses at a checkpoint. The app pulls the latest selector config, then resumes or tells the user |
| Reply still streaming, stalled, or cut off with a "Continue" button | End of reply detected from the stop button's state plus an idle timeout. The app clicks Continue. A half-written tool call is treated as incomplete, never executed |
| Tool call wrapped in a markdown code fence, mixed with prose, or slightly malformed | Tolerant parser. One automatic correction message; after two failed tries the task pauses and asks the user |
| AI calls a tool that doesn't exist, or passes invalid arguments | Rejected with the list of valid tools and the schema error. Nothing runs |
| Same tool call read twice (re-render, page refresh, AI repeats itself) | Every call has an ID. Already-executed IDs are skipped, so nothing runs twice |
| Batch where some calls are valid and some aren't | Whole batch is validated first. If calls depend on each other, none run until all are valid |
| User types in the chat while the loop runs | Loop pauses right away. The user's message is handled first |
| Logged out, session expired, captcha or Cloudflare check | Task pauses and the phone gets a notification. The user solves it in the desktop window. The app never auto-solves captchas |
| Provider silently switches to a smaller model after a cap | Model label read where visible, the user gets a warning, and risky steps ask for extra confirmation |
| Message cap reached | Checkpoint, then the user's chosen default: wait and auto-resume, or hand off |
| "Too many requests" or rate limiting | Exponential backoff with human-like pacing; never hammer the provider |
| Result longer than the chat's input limit | Summary plus a file reference; the full output is attached as a file only if needed |
| User deletes or archives the chat mid-task | Task state lives in the app, so it continues in a new chat from the checkpoint |
| Provider's own memory or custom instructions conflict with the harness | Harness instructions are restated at the start of every chat; conflicts get logged |
| Provider features (canvas, web search cards, artifacts) render outside the normal message area | Adapter reads only assistant message blocks it knows; unknown blocks are ignored and logged |
| User chats in Filipino, Japanese or any other language | Request format doesn't depend on language; parser only looks for the tool block |

### Files and folders

| Case | Handling |
| --- | --- |
| Move or rename would overwrite an existing file | Never overwrites. Adds a numbered suffix or asks; the preview shows the collision |
| File changed between preview and execution | Hash checked right before running. If it changed, that item is re-previewed |
| File locked or in use (common on Windows) | Retry a few times, then skip and report; the rest of the batch continues only if it doesn't depend on that file |
| Path tricks: `../`, symlinks, junctions, shortcuts pointing outside the scope | Real path resolved before the scope check; anything that lands outside is blocked |
| Windows path limits: over 260 characters, reserved names (CON, NUL), trailing dots or spaces | Validated before running, with a clear error and a suggested fix |
| Case-insensitive file systems (`Photo.png` vs `photo.png`) | Collision check is case-insensitive on Windows and macOS |
| Unicode, emoji or mixed encodings in names | Normalized to one Unicode form before comparing; original names kept in the journal |
| Huge folders (100k+ files) | Listings are paged and summarized as counts; the AI asks for more only when it needs it |
| Large or binary file read | Size limit; metadata sent instead of the content, unless the user approves |
| Disk fills up mid-batch | Stops at once, rolls back the partial batch, reports how much space is needed |
| Cloud-synced folders (OneDrive, Google Drive, Dropbox placeholders) | Detected and flagged. Avoids triggering mass downloads; warns about sync conflicts |
| Network drive disconnects | Task pauses; resumes after a re-check once the drive is back |
| Access denied, or the task needs admin rights | Reports it and never elevates permissions on its own |
| Antivirus blocks or quarantines a file | Shown as a failed step with the reason; no retry loop |
| Editing text files with CRLF line endings, UTF-16 or a BOM | Encoding and line endings preserved on write |
| Sensitive paths (`.ssh`, `.env`, browser profiles, password managers, keychains) | Denied by default, even inside the scope; the user has to unlock each one explicitly |

### Shell and processes

| Case | Handling |
| --- | --- |
| Command waits for interactive input | No stdin and a timeout; reported as "needs interaction" instead of hanging |
| Long-running command | Runs in the background with streamed output; only the result goes to the chat |
| Destructive commands (`rm -rf`, `del /s`, `format`, `git push --force`, `DROP TABLE`) | Pattern list forces approval every time, even when the shell tool is set to auto |
| Shell side effects that can't be undone (network calls, installs, pushes) | Labeled "not reversible" in the approval prompt |
| Different shells on each OS (cmd, PowerShell, bash, zsh) | The tool tells the AI which shell it's using; commands are run per OS |
| Processes left running after a task or a cancel | Tracked per task and killed on cancel or finish |
| Command prints secrets (tokens, passwords) | Output scanned and known secret patterns masked before anything goes to the chat |

### Undo and journal

| Case | Handling |
| --- | --- |
| User edited a file by hand after the task, then hits undo | Hash mismatch detected. Offers: keep their edits, restore the original, or save both copies |
| Undoing one step that later steps depend on | Dependent steps are shown; the user undoes them together or cancels |
| Undo only partly succeeds | Reports exactly what was restored and what wasn't, and why |
| App crashes or the PC loses power mid-batch | Write-ahead journal: each change is logged before it runs. On restart the app finds the unfinished batch and offers to roll back or finish |
| Journal storage grows with backups of big files | Deduplicated storage, a size cap and a retention period. Before backing up anything huge, the app asks whether to skip the backup (making that step irreversible) |
| The app's trash fills up | Auto-cleared after a set period; nothing is deleted for good without a final notice |
| Journal holds private content (old file versions) | Kept in a local app folder, excluded from cloud sync, wiped together with the task history |
| Undo for things outside the file system (sent messages, pushed commits, API calls) | Not possible; these are labeled irreversible before approval, never after |

### Security and permissions

| Case | Handling |
| --- | --- |
| Prompt injection in a file, web page or tool output | Tool output goes back into the chat clearly marked as data. After the AI has read untrusted content, the task is "tainted" and every write, delete, shell or network action needs approval, even ones that are normally automatic. A session token alone isn't enough, since the AI can repeat it |
| AI tries to send private data out (reads `.env`, then calls a web tool) | Sensitive paths denied by default; secret patterns masked; a read-then-send pattern inside a tainted task always needs approval |
| Approval fatigue | Batched previews, "allow for this task only" options, trust levels per tool. Never a global "allow everything" switch |
| Malicious or compromised third-party MCP server | Install warning, per-server permissions, pinned versions, and new tools shown for review after an update |
| Tampered adapter config or app update (supply chain) | Configs and updates are signed and checked before use |
| Other programs on the network trying to reach the app's local bridge | Listens on localhost or the tailnet only, requires the paired-device key, and has no open LAN port by default |
| Several people share one PC | Data, sessions and permissions are kept per OS user account |
| A work or school AI account with company rules | Onboarding warns that automating a work account may break company policy |

### Remote add-on: phone and controllers

| Case | Handling |
| --- | --- |
| Desktop asleep, off or offline | The phone shows the desktop's status clearly. Risky tasks aren't queued for later; Wake-on-LAN is optional |
| Connection drops mid-task | The task keeps running on the desktop. The phone resyncs from the activity log when it reconnects |
| Approval request gets no answer | Task pauses and waits. A timeout never counts as approval |
| Desktop and phone both send commands at once | One controller at a time; the other sees "controlled from phone" or "from desktop" and can take over |
| Lost or stolen phone | Risky approvals require a device PIN or biometrics. Revoke the device from the desktop or the account page |
| Several paired PCs | Device picker on the phone; each task shows which PC it runs on |
| Slow mobile data | Phone gets thumbnails and diffs, never full files |
| Relay server down | Falls back to the tailnet or local network if one is set up; otherwise shows that the relay is down |

### Remote add-on: headless nodes

| Case | Handling |
| --- | --- |
| Node has no screen to show approvals | Approvals always go to the paired controllers; the node's CLI can approve too (`galamay approve <id>`) |
| Service runs as root or admin | Refused by default; it runs as its own unprivileged user. Root needs an explicit flag and a warning |
| Controller and node on different app versions | Version handshake on connect. Tools the node doesn't support are hidden; outdated nodes get a prompt to update |
| Node restarts or crashes mid-task | Write-ahead journal on the node; the controller sees the node come back and resumes or rolls back from the checkpoint |
| One node in a multi-node task goes offline | Steps for that node pause; other nodes continue only if they don't depend on the missing one |
| Copy between nodes fails halfway | Destination writes are journaled, so partial copies get cleaned up; the source is never deleted until the copy is verified by hash |
| Node clock out of sync | Journal uses the node's monotonic order plus UTC; controllers show times converted, not trusted |
| Disk or resource limits on small machines (Raspberry Pi) | Node reports its free disk, CPU and memory; the harness warns before heavy jobs |
| Someone who has SSH access to the server edits the scope config | Config changes are logged and shown to the controllers on next connect |

### Memory and long tasks

| Case | Handling |
| --- | --- |
| Outdated project note | Every note shows its source and date; the user edits it, or the AI suggests an update when it notices the note is wrong |
| Memory conflicts with the current instruction | The instruction wins; the app offers to update the note |
| Someone tries to plant memory through a file | Only the user, or user-approved AI writes, can change project memory |
| Ledger summary drifts from reality | Ledger is rebuilt from journal facts; AI summaries only add the reasons for decisions |
| Resuming hours later and files have changed | State re-checked against disk before continuing; differences go to the AI as context |
| Handoff to a weaker model on another provider | User warned; risky steps ask for extra confirmation |
| Task restarts again and again from checkpoints without progress | Loop detector: if the same steps fail twice after a resume, the task stops and asks the user |
| Infinite agent loop (the AI keeps calling tools without finishing) | Step limit per task, a repetition detector and a stop button that's always visible |

### Vision

| Case | Handling |
| --- | --- |
| Too many images for one upload | Split across several contact sheets; the AI asks for full size only where needed |
| Image uploads unavailable on the user's plan | Falls back to metadata or the local vision model |
| Fine detail lost in thumbnails | AI can ask for single images at full size or a cropped area |
| Screenshot contains private info (other open windows, notifications) | Captures only the target app's window; the user can preview before it's uploaded |

### Platform and app

| Case | Handling |
| --- | --- |
| Different webviews per OS (WebView2, WKWebView, WebKitGTK) | Each adapter is tested per OS. A provider that doesn't load in a given webview gets a fallback: sign in through the system browser and drive that window |
| PC tries to sleep, or a minimized window gets throttled | The app keeps the system awake while a task runs and keeps the provider view active in the background |
| App update while a task runs | Update waits until the task reaches a checkpoint |
| Internet drops | Task pauses; local-only steps finish; the rest resumes when the connection is back |
| Time zone or clock changes affect schedules and rules | Times stored in UTC; local time used only for display |

### Accounts and terms

| Case | Handling |
| --- | --- |
| Provider flags or bans the account for automation | Onboarding clearly explains the risk and asks the user to opt in; pacing looks human; an API-key mode is available as the safe route |
| Provider changes its terms or blocks automation | Adapter can be switched off remotely per provider; the app keeps working with the others |
| User on a free plan with tight limits | Detected at sign-in; the app suggests small tasks and offers a handoff instead of failing halfway |

### Free pools

| Case | Handling |
| --- | --- |
| Agent chats flood the user's chat history | Use the provider's temporary or incognito chat mode where it exists; otherwise prefix chat titles with "Galamay" and offer cleanup of finished task chats |
| Provider memory picks up tool output (ChatGPT memory and similar) | Temporary chats where available; otherwise a notice suggesting the user turn provider memory off for Galamay chats |
| AI Studio saves prompts to the user's Google Drive (when autosave is on) | Detect it at sign-in and let the user choose; warn that file contents sent to the chat would land in Drive |
| Remaining quota isn't shown by the provider | Pool meter estimates from Galamay's own message count and the provider's cap banners, and is labeled as an estimate |
| Free tier falls back to a smaller model mid-task | Detected from the model label or the cap banner; risky steps need extra confirmation, or the task hands off |
| Provider is overloaded ("server busy", long queues) | Backoff, then hand off to the next signed-in provider instead of waiting forever |
| All signed-in pools are capped | Task pauses at a checkpoint with a clear "resumes at" time per provider; nothing is lost |
| Region-locked provider or model | Hidden from that user's provider list, with a short reason |
| Content filters refuse a harmless tool step (for example a file path that trips a filter) | Retry once with the request reworded by the harness; if refused again, hand off or ask the user |

### Interface layer

| Case | Handling |
| --- | --- |
| Converting the reply to markdown breaks code blocks, tables or math | Use the provider's own copy output where available; compare against the rendered page; offer "View original" on any message |
| Reply contains something the app can't render | See-through window to the real element; if it can't be lined up, a placeholder with "Open in original" |
| Provider list is virtualized and the element isn't on the page right now | Provider page scrolled until the element exists, then lined up; otherwise the placeholder |
| Window drifts out of line on scroll, resize or a late-loading image | Position re-checked on every scroll and layout change; while it's moving, the window shows a placeholder instead of the wrong part of the page |
| Click inside a window lands on the wrong provider element | Clicks pass through only when the window is lined up within a few pixels; otherwise it opens Original mode |
| Captcha, sign-in or error appears while in Unified mode | `state()` reports "needs user" and the app switches to Original mode with a short banner saying why |
| User types in the hidden provider composer by accident | Not possible in Unified mode, since the top layer covers it. In Original mode the app treats it as a user message and pauses the loop |
| Provider page gets throttled or put to sleep | The page is never fully hidden or minimized, only covered, so the browser keeps it active |
| Top webview transparency or stacking not supported on a platform | Fallback: side-by-side split, or Original mode with a slim app toolbar on top |
| Provider streams a long reply | The interface renders the stream live from `onStream`; tool cards appear as soon as a complete tool block arrives |
| App-sent messages with hidden markers show up in the provider's own history or share links | Markers are short and readable ("\[app result\]"), so shared chats still make sense to whoever opens them |
| Provider scripts trying to read local outputs | Never possible: local content lives only in the top webview's own origin; only text actually sent to the AI enters the provider page |

## Roadmap

Each milestone has a gate. The next one doesn't start until the gate passes.

1. **Feasibility spike.** Test sign-in inside the Tauri webview (and the Android webview) for AI Studio, Gemini, ChatGPT, Claude, DeepSeek and Kimi, and confirm two stacked webviews with a transparent top layer work on Windows, macOS, Linux and Android. Gate: AI Studio plus at least one other provider sign in and stay signed in across restarts.
2. **First loop.** One provider (AI Studio playground, using its System Instructions box), filesystem tools only: parse → execute → result → continue, with call IDs, end-of-reply detection, and the layered interface showing tool cards in Unified and Original modes. Gate: "Organize my Downloads" finishes end to end 9 times out of 10.
3. **Safe to use.** Write-ahead journal, undo, file versions, batch preview, folder scopes, sensitive-path denylist, taint tracking, history view. Gate: any task can be rolled back, including after a forced crash.
4. **Usable by non-devs.** Onboarding demo, built-in Rust tools, one-click MCP installs, remote selector config, health checks, pool meter. Gate: a friend sets it up without help.
5. **Memory and long tasks.** Task ledger, checkpoints, fresh-chat resume, project memory, wait-or-handoff at caps. Gate: a 100-file task finishes across 3+ chats with nothing redone or skipped.
6. **More providers and vision.** Adapters for Gemini, ChatGPT, DeepSeek, Qwen, Kimi and Claude first, then Copilot, Grok, Meta AI, Z.ai, Le Chat, Perplexity and Duck.ai, cross-provider handoff, metadata and contact-sheet vision. Gate: a task started in one provider finishes in another; the shirt-sorting scenario works using real vision.
7. **Remote add-on (optional).** Split controller and node, Android controller, headless node with CLI, pairing, local network and tailnet first, relay later. Gate: from a phone, run and undo a task on a headless Linux server.
8. **Platform.** Multi-node tasks, community adapters, shared workflows, event rules, optional API-key mode.

## Positioning

**Category:** local-first, multi-provider agent harness for the desktop, with an optional add-on for phone control and other machines.

**One line:** Turn the free web AI chats you already use into a real agent on your computer, safely and reversibly.

**Name:** Galamay is Tagalog for an octopus's tentacles, and figuratively for the agents who carry out someone's orders. Most of an octopus's neurons sit in its arms, so each arm can act on its own while following one mind. That's the controller-and-node design: one AI in the chat, many arms on many machines, each enforcing its own rules. Pronounced ga-LA-my.

**Tagline:** From Chat to Agent.

**Who it's for first:** anyone with a free or paid web AI account who wants it to do real work on their computer, without API keys, a GPU, a local model or a terminal agent. Early adopters: creators and developers who already live in these chats.

## Sources

- [ChatGPT developer mode docs (OpenAI)](https://developers.openai.com/api/docs/guides/developer-mode)
- [Codex is included across ChatGPT plans (OpenAI Help)](https://help-lb.openai.com/en/articles/11369540)
- [ChatGPT and Codex shared usage limits from December 2026 (TechRepublic)](https://www.techrepublic.com/article/news-chatgpt-codex-shared-usage-limits/)
- [ChatGPT connectors and the Secure MCP Tunnel (Bento)](https://heybento.ai/blog/chatgpt-connectors)
- [Gemini API rate limits (Google)](https://ai.google.dev/gemini-api/docs/rate-limits)
- [Google AI Studio free tier limits and data use (free-llm-api-resources)](https://mintlify.com/cheahjs/free-llm-api-resources/providers/free/google-ai-studio)
- [MCP SuperAssistant (Firefox Add-ons)](https://addons.mozilla.org/en-US/firefox/addon/mcp-superassistant)
- [Nexus launch post](https://sneo.hashnode.dev/i-built-an-open-source-tool-for-chatgpt-web)
- [OpenAI Terms of Use](https://openai.com/policies/terms-of-use/)

Free web chat limits and availability:

- [Best free AI chatbots 2026, limits explained (The AI Rankings)](https://theairankings.com/best-free-ai-tools/)
- [The 9 best free AI chatbots in 2026 (elevatex)](https://elevatex.de/blog/future-of-work/free-ai-chatbots/)
- [Best AI chatbots 2026, free tiers compared (Riverfront Times)](https://www.riverfronttimes.com/best-ai-chatbot/)
- [Duck.ai free models (DuckDuckGo Help)](https://duckduckgo.com/duckduckgo-help-pages/aichat/chat-models)
- [Free GLM access, including chat.z.ai (Novita)](https://blogs.novita.ai/glm-free-api/)

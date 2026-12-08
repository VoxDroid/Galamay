# Galamay

Galamay lets an AI chat that runs in the browser work on files on your
computer, inside folders you grant, with your approval for every change and
undo for all of it.

It has two parts. A browser extension (Manifest V3, for Chrome and Edge) runs
on the chat provider's own page. When the AI's reply contains a fenced
`galamay` block of tool calls, the extension passes the reply to a desktop
companion app (Tauri 2, Rust, Svelte 5). The app's engine parses the calls,
its node runs the file tools inside the granted folders, asking you first
where the rules say so and journaling every change, and the extension types
the results back into the chat as the next message.

The project is early. No real chat site works with it yet; see "State" below.

## How the parts fit

```
 browser                                     desktop
+----------------------------------+        +--------------------------------------+
| extension                        |        | desktop app (Tauri) or galamayd      |
|                                  |  one   |                                      |
|  content script on the chat page | Web-   |  engine   link server, pairing,      |
|    reads the AI's replies        | Socket |           tasks, approvals           |
|    types text into the composer  |--------|  protocol parser, text for the chat  |
|  side panel                      | 127.0. |  node     scopes, file tools,        |
|    cards, approvals, undo        | 0.1    |           journal, undo              |
+----------------------------------+        +--------------------------------------+
```

The extension makes no decisions; it reads, types and shows. The engine and
the node run on the desktop and decide everything. The link listens on
`127.0.0.1` only, on the first free port of 47615 to 47624, and the two
sides prove to each other that they share a key made when you paired them.

## Repository layout

| Path | What it is |
| --- | --- |
| `crates/galamay-protocol` | Wire types, the tool-call parser, the text Galamay puts into the chat, and the pairing and session crypto. No I/O. |
| `crates/galamay-node` | Scopes, permissions, the file tools, the write-ahead journal (SQLite) and undo. |
| `crates/galamay-engine` | The local WebSocket link, pairing, tasks and the harness loop, and `galamayd`, a headless binary that drives the engine over JSON lines. See its [README](crates/galamay-engine/README.md). |
| `apps/extension` | The browser extension (TypeScript, Svelte 5, Vite). |
| `apps/desktop` | The desktop app (Tauri 2, Svelte 5); it hosts the engine. See its [README](apps/desktop/README.md). |
| `tests/e2e` | End-to-end tests: the real `galamayd`, the real extension in Chromium, a mock chat page and real files. See its [README](tests/e2e/README.md). |
| `design/` | The app icon and UI glyphs (Blender sources and exports), the fonts and `tokens.css`. |
| `docs/protocol.md` | The contract between the parts. |
| `docs/design.md` | The visual design guidelines. |
| `Galamay — Concept v2.md`, `Galamay — Concept v3.md` | Earlier concept documents, kept as history. Where they differ from `docs/protocol.md`, the protocol is right. |

## State

What works, and is covered by tests:

- Pairing the extension with the engine by a six-digit code, and the
  authenticated link after it.
- The whole loop against the mock chat page of the extension's development
  build: a reply with tool calls, approval in the side panel or the desktop
  app, the file operation, the results typed back into the chat, and undo.
- The file tools `fs.list`, `fs.stat`, `fs.read`, `fs.mkdir`, `fs.write`,
  `fs.copy`, `fs.move` and `fs.delete`, the scope and sensitive-path rules,
  the journal, undo and recovery after a crash.
- The desktop app: pairing, granted folders, approvals, task history and undo
  of a task or a single step.

What does not exist yet:

- **No real chat provider.** The extension needs an adapter per chat site,
  and none has been written. The production build ships with no provider at
  all, so it does nothing on any site. Only the development build has one,
  for the mock chat page the tests use. Galamay cannot be used with a real AI
  chat yet.
- **Windows only.** It has been built and tested on Windows and nowhere else.
  Parts of the code handle other systems, but they have never been built or
  run there.
- **No releases.** There are no installers and no store listing. Everything
  is built from source.
- **No licence.** No licence has been chosen for this code yet, so no rights
  to use, copy or change it are granted. The fonts in `design/fonts` are under
  the SIL Open Font License 1.1, and each family ships with its `OFL.txt`
  (see [design/fonts/README.md](design/fonts/README.md)).
- Galamay version 1, the first release, covers one desktop computer and file
  tools only. (Its link protocol is wire version 3; `docs/protocol.md` keeps
  the two numbers apart.)

## Safety model

Every reply from the AI, and everything a tool reads, is treated as
untrusted. A tool call can only touch folders you granted; a few kinds of
paths (keys, credentials, browser profiles, Galamay's own data) are blocked
even inside them; writes need your approval unless you allowed that tool for
the task, and deletes and overwrites need it every time, as does every
change once the task has read a file's content. An approval counts
only for the exact call you were shown. Every change is journaled before it
is made, so it can be undone, and deleted files go to Galamay's own trash.
A reply from the AI is acted on at most once, and each call in it runs at
most once, also after the app restarts: the engine records them on disk
before it acts, and acts on nothing it cannot record. The rules are in [protocol section 7](docs/protocol.md#7-scopes-and-permissions)
and [section 8](docs/protocol.md#8-journal-and-undo).

The link between the extension and the app is open to any program on the
same computer, so it is authenticated. Pairing runs CPace over ristretto255
from the six-digit code; the session that follows uses proofs under the key
pairing made ([section 2](docs/protocol.md#2-local-link)). The construction is
built from established libraries, but it has not been independently audited.

What Galamay does not protect against is written down: see
["Known limits"](docs/protocol.md#known-limits) for the link and
["Known limits of version 1"](docs/protocol.md#known-limits-of-version-1) for
the file tools.

## Prerequisites

- **Rust**, edition 2024. The workspace declares `rust-version` 1.85, and the
  desktop crate 1.92 (Tauri 2.13 needs it), so building the whole workspace
  takes Rust 1.92 or later.
- **Node.js and pnpm.** The repository pins no version of either. The lockfile
  is pnpm lockfile version 9.0, so use pnpm 9 or later. The scripts run
  TypeScript files with plain `node`, which needs Node.js 22.18 or later.
  The installed dev dependencies narrow that through their `engines` fields:
  Vitest accepts Node 22 (22.12 or later), 24, and 26 or later; WebdriverIO,
  used only by the desktop app's real-window tests, accepts 22.23.4 or later
  on 22, 24.22.1 or later on 24, and 26.12.1 or later.
- **For the desktop app**, the Tauri 2 prerequisites for Windows: the
  Microsoft C++ Build Tools and the WebView2 runtime (see
  <https://v2.tauri.app/start/prerequisites/>).
- **For the browser tests**, Playwright's Chromium:
  `npx playwright install chromium` in `apps/extension`.
- **For the desktop app's real-window tests**, tauri-driver
  (`cargo install tauri-driver --locked`); `pnpm e2e:setup` downloads the
  matching Edge WebDriver.

## Build and run

Install the JavaScript dependencies once, at the repository root (there is
no root `package.json`; `pnpm-workspace.yaml` lists `apps/*` and `tests/*`):

```
pnpm install
```

Rust crates, from the repository root:

```
cargo check --workspace
cargo build --workspace
cargo run -p galamay-engine --bin galamayd -- --data <folder> [--port <port>]
```

`galamayd` reads one JSON command per line on stdin and prints events and
replies on stdout; for example `{"cmd":"pair"}` prints a pairing code and
`{"cmd":"add_scope","path":"C:/Users/me/Downloads","access":"read_write"}`
grants a folder. The full list is in the
[engine README](crates/galamay-engine/README.md#galamayd).

Extension, in `apps/extension`:

```
pnpm build        # production build into dist/production (no providers)
pnpm build:dev    # development build into dist/development (mock chat provider)
pnpm mock-chat    # serves the mock chat page on http://127.0.0.1:47690
```

To try it by hand, load `dist/development` as an unpacked extension
(`chrome://extensions` or `edge://extensions`, developer mode, "Load
unpacked"), start `galamayd` or the desktop app, pair with the code it
shows, grant a folder and open the mock chat page.

Desktop app, in `apps/desktop`:

```
pnpm tauri dev    # runs the app against the Vite dev server
pnpm build        # emoji check, then tauri build --no-bundle: target/release/galamay.exe
```

The app keeps its data in `%LOCALAPPDATA%\com.galamay.desktop\engine` unless
`--data-dir=<folder>` or `GALAMAY_DATA_DIR` says otherwise.

## Tests

Rust, from the repository root:

```
cargo test --workspace
```

Extension, in `apps/extension`:

```
pnpm test         # unit tests (Vitest)
pnpm typecheck
pnpm lint
pnpm e2e          # development build, then Playwright in Chromium
```

Desktop app, in `apps/desktop`:

```
pnpm test         # unit tests (Vitest)
pnpm rust:test    # command-layer tests against a real engine
pnpm e2e          # real-window tests; needs target/release/galamay.exe from pnpm build
pnpm check        # every check in order, including the release build and pnpm e2e
```

End to end, in `tests/e2e`:

```
pnpm e2e          # builds galamayd and the extension, then runs every spec
```

The extension's browser tests and the end-to-end suite use fixed ports: the
engine's 47615 to 47624 and the mock chat's 47690 (the extension's tests also
use 47691). Run one suite at a time, with those ports free; a running Galamay
app on one of them gets in the way.

## Documents

- [docs/protocol.md](docs/protocol.md) is the contract: the link and pairing,
  every wire message, the call format, the text put into the chat, the tools,
  the scope rules, the journal and the task rules. Code follows it.
- [docs/design.md](docs/design.md) covers the icon, colour and type tokens,
  motion, components and glyphs.
- `design/tokens.css` holds the design tokens both apps use.

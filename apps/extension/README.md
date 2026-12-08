# Galamay browser extension

A Manifest V3 extension for Chrome and Edge (116 or later). It connects a
chat page to the Galamay desktop app over the local link
(`ws://127.0.0.1`, ports 47615 to 47624, `docs/protocol.md`): it passes the
user's messages and the AI's replies to the app, types the app's results
into the chat, and shows the app's steps and approval requests in the side
panel, where the user allows, denies, stops or undoes them. The pairing
page (the extension's options page) pairs it with the app using the
six-digit code the app shows.

No chat site is supported yet. The production build has no provider, so it
does nothing on any web page, and its side panel says so. The only provider
is the mock chat used by the tests, and it exists only in the development
build.

## Scripts

| Command | What it does |
| --- | --- |
| `pnpm assets` | Copies the design tokens, glyphs, fonts and icons from `design/` into `src/generated` (not committed). The other scripts run it first. |
| `pnpm build` | The production build, into `dist/production`. |
| `pnpm build:dev` | The development build, into `dist/development`. |
| `pnpm typecheck` | TypeScript and svelte-check, failing on any warning. |
| `pnpm lint` | ESLint, failing on any warning. |
| `pnpm test` | The unit tests and the build tests (Vitest). The build tests make both builds in a temporary folder and check them. |
| `pnpm e2e` | The development build, then the browser tests (Playwright, headless Chromium, one test at a time). |
| `pnpm mock-chat` | Serves the mock chat on `http://127.0.0.1:47690` for trying the development build by hand. |

## The two builds

Both builds have the side panel, the pairing page and the background service
worker, and ask for the `storage`, `sidePanel` and `alarms` permissions and
no host access. The extension pages may connect only to
`ws://127.0.0.1:47615` to `47624`.

- **Production** (`dist/production`): no provider, no content script,
  nothing web accessible, minified, no source maps.
- **Development** (`dist/development`): the mock chat provider on
  `http://127.0.0.1:47690` and `http://127.0.0.1:47691` (the second one
  without chat ids in its addresses), the content script for those two
  origins, source maps, and counters the browser tests read to measure how
  the panel keeps up with a long task.

## What web pages can reach

In both builds `externally_connectable` lists no ids, so no web page and no
other extension can send the extension messages.

- **Production**: nothing. The extension runs no code in any page and has no
  web accessible file.
- **Development**, on the two mock chat origins only:
  - The content script runs in the browser's isolated world, in the top frame
    only. It reads the chat page and types into its composer: the
    instruction block in front of a message the user sends, and the text the
    app sends. It does not listen to `window.postMessage` or custom DOM
    events, and it ignores events that were not made by the user.
  - A status chip in a closed shadow root, showing one of four words (idle,
    working, needs approval, paused) and its glyph, never a file name or
    content.
  - One web accessible file, the chip's font, under a URL that changes every
    browser session.

## Approvals

The desktop app and the side panel show the same approval request, and a
call can be decided in either (`docs/protocol.md` section 9, "Approval").

- The app's newest `approval` for a task is the whole list the panel
  offers: a call it leaves out, because it was decided in the app, is no
  longer shown, and "Allow all" and "Deny all" count only the calls still
  open.
- An answer given in the panel shows as sent ("You allowed this. Waiting
  for the Galamay app to confirm.") until the app settles it. The panel
  never marks a call allowed or denied on its own word; the app's steps and
  its next request or task state say what happened.
- An answer that comes too late (`not_waiting`) decides nothing. The panel
  says "This was already answered, perhaps in the Galamay app. Nothing was
  changed." as a plain note, and the calls of that answer still open can
  be answered again.
- The user never sees an error code. Each error from the app is put in
  words that say what was asked and what came of it
  (`src/shared/app-error-words.ts`).
- The app's answer about a task lasts until the task moves on: the app's
  next request or task state for it, the user's next answer, stop or undo
  for it, or a new connection to the app takes it away. A refusal from the
  panel itself goes once the task's state or its open calls change.

## What is stored

- **`chrome.storage.local`, key `galamay.pairing`**: the pairing key
  (`{ version: 3, link_key }`), plus up to 4 unconfirmed keys while a pairing
  whose last step was cut off is being checked (`docs/protocol.md`
  section 2). Kept until the user chooses "Forget this pairing" on the
  pairing page, or the extension is removed. The code and the rest of the
  pairing exchange are never stored. A record from link version 1 or 2 has
  its secret removed and only `{ version }` is kept, so the user is asked to
  pair again.
- **`chrome.storage.session`, key `galamay.state`**: in memory only,
  readable only by the extension's own pages and worker, and cleared when
  the browser closes or the extension is reloaded or updated. It lets a
  restarted service worker go on where it was. It holds:
  - per chat tab: its provider, chat id and state, the instruction block,
    the hashes of the blocks already put into each chat (up to 200), and
    which reply turns were already reported;
  - the tasks (at most 50): state, steps (the newest 200 per task, and
    1,500,000 characters of steps across all tasks), the approval request
    and the answers sent from the panel that the app has not settled yet,
    the undo report, the app's last answer about the task and the paths
    they name;
  - the record of each text the app had typed (at most 500; the text itself
    is not kept);
  - messages waiting for the app while it is away (at most 200), which can
    hold the user's messages and the AI's replies;
  - notices for the side panel (at most 20).

## Tests

The unit and build tests (`pnpm test`) open no network port.

The browser tests (`pnpm e2e`) start a fake Galamay app on port 47615, and in
some tests 47616 or 47617, and the mock chat on 47690 and 47691. The
extension under test looks for the app on all of 47615 to 47624, so nothing
else may listen on those ports, or on 47690 and 47691, while the tests run.
They keep their browser profiles and builds under
`%PUBLIC%\galamay-extension-tests` on Windows (the system temporary folder
elsewhere), or under `GALAMAY_E2E_ROOT` when it is set. The screenshot tests
write to `test/screenshots`.

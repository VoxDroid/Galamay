# Galamay browser extension

A Manifest V3 extension for Chrome and Edge (116 or later). It connects a
chat page to the Galamay desktop app over the local link
(`ws://127.0.0.1`, ports 47615 to 47624, `docs/protocol.md`): it passes the
user's messages and the AI's replies to the app, types the app's results
into the chat, and shows the app's steps and approval requests in the side
panel, where the user allows, denies, stops or undoes them. The pairing
page (the extension's options page) pairs it with the app using the
six-digit code the app shows.

Supported chat sites: **Google AI Studio** (`aistudio.google.com`),
**Gemini** (`gemini.google.com`), **ChatGPT** (`chatgpt.com`), **Grok**
(`grok.com`) and **claude.ai** (`claude.ai`). Each was recorded by hand in a
signed-in browser on 2026-12-09, and each is tested against sanitized
copies of those pages (`test/fixtures/providers/`): unit tests in jsdom, and
browser tests that serve the copies at the site's real address. None has
been tried live with Galamay; how they behaved live was checked by hand on
the recording date only, and the sites can change at any time. What each
site does, what is not confirmed yet, the sites' terms and a checklist for
trying them by hand are in `docs/providers.md`.

Gemini has a second page design that was not recorded and is not supported.
On it Galamay finds no message box and the side panel says so; it reads and
types nothing there. Project chats on Grok and GPT or project chats on
ChatGPT are left off, as their addresses were not recorded.

The development build also has the mock chat the tests use.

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

- **Production** (`dist/production`): the providers of the supported chat
  sites, the content script for exactly `https://aistudio.google.com/*`,
  `https://gemini.google.com/*`, `https://chatgpt.com/*`,
  `https://grok.com/*` and `https://claude.ai/*` (a build test checks the
  list), minified, no source maps.
- **Development** (`dist/development`): the same providers, plus the mock
  chat on `http://127.0.0.1:47690` and `http://127.0.0.1:47691` (the second
  one without chat ids in its addresses), the content script for those
  seven origins, source maps, and counters the browser tests read to measure how
  the panel keeps up with a long task.

## What web pages can reach

In both builds `externally_connectable` lists no ids, so no web page and no
other extension can send the extension messages.

In both builds, on the origins of the supported chat sites only (and, in
the development build, the two mock chat origins):
  - The content script runs in the browser's isolated world, in the top frame
    only. It reads the chat page and types into its composer: the
    instruction block in front of a message the user sends, and the text the
    app sends. It does not listen to `window.postMessage` or custom DOM
    events, and it ignores events that were not made by the user.
  - A status chip in a closed shadow root, showing one of five words (idle,
    working, needs approval, paused, not sent) and its glyph, never a file
    name or content.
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
- Only a change that creates something (risk `write`) can be allowed "For
  the rest of this task" (`docs/protocol.md` section 7 item 7). The choice
  is offered only while such a change is open, and says so. Allowing a
  delete or a replacement always goes with "once", and its card says the
  allow counts for this time only. "Allow all" over a mix with "For the
  rest of this task" goes to the app as two answers, the creating changes
  with "task" and the others with "once", and the sheet says which is
  remembered. If the app refuses one of the two, the refused changes get
  their buttons back and the note says the other answer was sent. A deny
  is always sent with "once".

## Turns and Galamay's own text

Which message is which is decided by element, never by position in the
page (`src/content/adapter.ts`). Provider adapters are written against
this; see `ProviderSpec` in `src/providers/spec.ts`.

- A user message is new only when it appears below the last message already
  seen. Older history a page loads above, or a list it draws again, is never
  new. With `ProviderSpec.messageId` (the attribute that holds the page's
  own id for a message) a message drawn anew is recognised by its id;
  without it, by element, and only when no seen message is left on the page
  by the count of messages.
- The reply to a message is the first assistant message after it, and once
  found it is followed as that element (or that id) until it is finished.
  Its turn is fixed when it is asked for, above every turn used in the
  conversation: the background keeps the highest turn per chat across
  browser restarts and gives it to the page. History loaded later never
  changes a turn.
- Text Galamay typed is its own from the moment it is typed until it is seen
  sent, however it goes out: the send button, the user pressing Enter on it,
  or the user sending it later after `not_sent`. It counts as that send and
  is never reported as a user message. If the composer empties without the
  text being seen sent within 10 seconds, the send is `not_sent` (final).
- A message the user sends counts when it is seen on the page and matches
  what was sent (white space aside); every quick send is reported. The
  instruction block counts as delivered only when the message with it is
  seen, and the user's own text is reported as typed, even when the page
  draws the block otherwise. A block that went into a chat without an id
  carries over to the id only while that message is still on the page.
- A reply the page writes again without a new message (regenerated, the
  message that asked was edited, a cut-off reply continued) is reported
  again with the turn it replaces, never a new one, once it is seen in
  progress. When the app has already acted on that turn it answers
  `turn_used`, and the side panel says the new answer was not used and
  nothing ran.

## What a provider spec can say

A real chat site is described by data only (`ProviderSpec` in
`src/providers/spec.ts`); the shared adapter does the rest. Beyond the
selectors, a spec can say:

- **How text goes in** (`composer.insert`): a textarea's value, the
  browser's text insertion (ProseMirror, Tiptap), an `insertText` input event
  (Lexical), one line at a time (Quill), or a paste under a stated length in
  characters or UTF-8 bytes. The ways are tried in order; none is a paste
  unless the spec lists it. After each, the composer is read back: only the
  exact text counts. When the site turns the text into an attachment
  (`composer.attachment`), the attachment is removed with the site's own
  control and the send fails as `pasted_as_attachment` (final). When no way
  gets the text in as text, the composer is emptied and the send fails as
  `not_inserted`; nothing is written into the page behind the editor's back.
  When this happens to a message the user sends, the instruction block
  cannot go in front of it: their text is put back, nothing is sent, and the
  side panel and the chip ("not sent") say so and what to do.
- **Which key sends** (`sendKey`): Enter, or Ctrl+Enter where Enter is a new
  line. Galamay itself always clicks the send control.
- **When a reply is finished**: a marker on or inside the reply, or in its
  turn wrapper (`replyDoneScope`); a marker that comes early, after which the
  text must also stay quiet for `settleMs` (`settleAfterDone`); a send
  control that reads "Stop" while the site writes (`stopText`); attributes
  to watch (`observe`); and whether a zero-size element counts as shown
  (`strictVisibility`).
- **How a reply is read**: the final content element, or the one written
  into while streaming (`streamingContent`); parts to leave out
  (`replyIgnore`); and the site's code blocks (`codeBlock`): where the exact
  code is (an element, an attribute, or editor lines in order), where the
  language tag is, and a trailing line break the site always adds. A lost
  language tag is acceptable; a lost byte of code is not. Inline code drawn
  without a `code` element is named by `inlineCode`. List items are found
  also where the site wraps each in an element of its own, and their
  markers are written by Galamay, as some sites draw them only by CSS.
- **Identity**: the chat id from the address (a temporary id must not
  match), a message id read from inside the message (`messageIdFrom`) and ids
  that are only temporary (`messageIdTemporary`), the exact text of a user
  message from a site-specific place, optionally line by line from the
  elements named (`userText`), and whether a sent message
  is recognised by its letters only, for sites that draw it as markdown
  (`ownTextMatch`).
- **Where Galamay works** (`paths`): elsewhere on the site it reads nothing
  and sends nothing.
- **States**, reported and never acted on: signed out, bot check (also by
  address, `captchaUrl` and `signedOutUrl`), message limit, a dialog that
  needs the user, and a design of the site that is not supported
  (`unsupported`).

When the composer or the message list of a supported site is not found, or
the page is not a chat page of the site, or its design is not supported, the
side panel says so by name. The content script never writes HTML into a page
(some sites enforce Trusted Types); a unit test checks its files for HTML
sinks.

## What is stored

- **`chrome.storage.local`, key `galamay.durable`**: what must outlive a
  browser restart and an extension reload or update. It holds no text that
  was typed and no chat address, only hashes and numbers:
  - the record of each text the app had typed, keyed by a hash of its task
    and seq (at most 500). A send whose record cannot be written is not
    typed; the app is answered `not_recorded`. After a browser restart or an
    extension reload, a send still pending is settled as possibly sent
    (`page_left_during_send`) and never typed again;
  - for a conversation that started without a chat id, the hash of its id
    and the name it was first given (at most 500), so a reload or restart
    never gives it a second name;
  - the highest turn used in each chat (at most 500).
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
  - whether this browser session has settled the sends left from before
    (key `galamay.boot`);
  - the tasks (at most 50): state, steps (the newest 200 per task, and
    1,500,000 characters of steps across all tasks), the approval request
    and the answers sent from the panel that the app has not settled yet,
    the undo report, the app's last answer about the task and the paths
    they name;
  - messages waiting for the app while it is away (at most 200, and at most
    3,000,000 bytes, the oldest dropped first with a notice: 200 replies of
    170,000 characters would be some 34 MB, past the 10 MB this storage
    holds), which can hold the user's messages and the AI's replies;
  - notices for the side panel (at most 20).

## Tests

The unit and build tests (`pnpm test`) open no network port.

The chat site fixtures (`test/fixtures/providers/<site>/<date>-<state>.html`)
are copies of recorded pages, reduced to what the specs read and sanitized:
no account name, address, avatar or conversation id of the recording, and no
account index in any address. A fixture is replaced by a newer recording,
never edited to make a test pass.

The browser tests (`pnpm e2e`) start a fake Galamay app on port 47615, and in
some tests 47616 or 47617, and the mock chat on 47690 and 47691. The chat
site tests answer every request to the sites' origins themselves, from the
fixtures; nothing reaches the real sites. The
extension under test looks for the app on all of 47615 to 47624, so nothing
else may listen on those ports, or on 47690 and 47691, while the tests run.
They keep their browser profiles and builds under
`%PUBLIC%\galamay-extension-tests` on Windows (the system temporary folder
elsewhere), or under `GALAMAY_E2E_ROOT` when it is set. The screenshot tests
write to `test/screenshots`.

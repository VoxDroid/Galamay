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
browser tests that serve the copies at the site's real address. Galamay
was run by hand on the live sites once, on 2026-12-09: it worked on Gemini,
ChatGPT, Grok and claude.ai; on AI Studio it failed, which is fixed but not
yet checked live again. The sites can change at any time. What each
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

## Switching Galamay off

At the top of the side panel, "Galamay is on" switches Galamay on or off in
this browser, and "On <site>" switches it off on the site of the tab shown
while it stays on elsewhere. Both are on by default, are kept in
`chrome.storage.local` (so they outlive a browser restart), and apply at
once to every open chat page. The link to the app stays connected.

Off, the content script leaves the chat page alone: it puts no instruction
block in front of the user's messages, does not touch Enter, Ctrl+Enter or
the send button (they do what the site does), types nothing, and reads and
reports no message or reply. The chip says "off".

- **A task under way.** A text the app asks to type is refused, untyped and
  unrecorded, with the delivery error `Galamay is switched off in the
  browser`; the app sends it once more and then pauses the task, quoting
  those words (`docs/protocol.md` section 9, "Delivery"). The side panel
  says "Galamay is switched off in the browser. Switch it on to let the task
  go on." while the task of the tab is running, waiting for an approval or
  paused. A reply the app was waiting for when Galamay was switched off is
  not read, so such a task stays waiting in the app; once Galamay is on, the
  user's next message in the chat lets it go on (section 9). The wire
  protocol has no message for "paused by the browser", so none was added.
- **Typing under way.** Text Galamay is typing at the moment it is switched
  off (its own message, or the block in front of the user's message) is
  finished and seen sent first, within the few seconds a send takes (at most
  15 for a message with the block that never shows), so nothing half-typed
  is left in the composer. Then the page is let go.
- **On again.** What the page shows is history, as on a page load: messages
  and replies from while Galamay was off are never reported. A chat that
  never got the instruction block gets it in front of the next message the
  user sends there, once, whether it is new or was under way while Galamay
  was off; a chat that got it does not get it again. On a site without chat
  ids in the address, the block goes in again when the message that carried
  it is gone from the page (another conversation).
- **Page loads.** A page reports nothing until the background has said
  whether Galamay is on there; if it is off, what the page saw meanwhile is
  dropped.

## Galamay's text collapsed in the chat

The instruction block and the results Galamay types are long, and they stay
in the chat as the user's messages. On the page they are shown as one line
with a Show button: "Galamay instructions", or for results the count and the
tool and status of each ("Galamay: 1 result, fs.read ok"; past 60
characters, a count by status). Show reveals the message exactly as the
site drew it; Hide collapses it again. "Collapse Galamay's text in the chat"
under "Galamay is on" in the side panel turns this off (on by default, kept
in `chrome.storage.local`, applied at once to every open chat page). While
Galamay is off nothing is collapsed.

- **Display only.** What was typed and sent is unchanged. Collapsing sets an
  attribute (`data-galamay-fold`, or `data-galamay-fold-line` on a line) that
  one page rule hides, and puts one element of Galamay's own (the chip, in a
  closed shadow root) just before the message text. No element of the site
  is moved, wrapped or removed, and no HTML is written. Reading a message,
  recognising a send and delivering text never look at what is collapsed;
  a test reads every site's messages collapsed, shown and not collapsed and
  gets the same text.
- **What is collapsed.** Only a message that is wholly Galamay's: a results
  message (`[galamay results]` to its end marker, nothing after it), or the
  block alone. The first message of a chat holds the block and the user's
  own words: where the site draws each line in an element of its own
  (`ProviderSpec.fold.lines`), only the lines of the block are collapsed,
  and only when they hold nothing but the block; where it draws one text
  (ChatGPT, Grok), nothing is collapsed. The user's own words are never
  hidden, and a message the user wrote that quotes a marker is left alone.
- **When the site draws again.** The chip and the attribute are put back
  through the adapter's observer, at most once every 200 ms, and only for
  messages that lost them. A message the site redraws more than 20 times in
  10 seconds is given up on and shown whole.
- **The chip's words** come from the drawn text. Where a site draws lines
  its own way and loses the line breaks the results headers need, the chip
  says "Galamay results", or the full words when Galamay typed that text in
  this page.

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
  - A status chip in a closed shadow root, showing one of six words (idle,
    working, needs approval, paused, not sent, off) and its glyph, never a
    file name or content.
  - Before each collapsed message of Galamay's, a chip in a closed shadow
    root with its words and a Show button (see above).
  - One style rule in the page: `[data-galamay-fold="closed"],
    [data-galamay-fold-line="closed"] { display: none !important }`.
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
- **Collapsing Galamay's text** (`fold`): the element of a user message
  that holds its text (`body`), and, where the site draws each line or
  paragraph in an element of its own, those elements (`lines`), so that the
  block alone can be collapsed in a first message. Without `lines` a first
  message is never collapsed.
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
  was typed and no chat address, only hashes, numbers and the switches:
  - the record of each text the app had typed, keyed by a hash of its task
    and seq (at most 500). A send whose record cannot be written is not
    typed; the app is answered `not_recorded`. After a browser restart or an
    extension reload, a send still pending is settled as possibly sent
    (`page_left_during_send`) and never typed again;
  - for a conversation that started without a chat id, the hash of its id
    and the name it was first given (at most 500), so a reload or restart
    never gives it a second name;
  - the highest turn used in each chat (at most 500);
  - the side panel's switches: whether Galamay is on, the providers (by
    id) it is off on, and whether Galamay's text is collapsed in the chat.
    Absent in what older versions stored, which means on.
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

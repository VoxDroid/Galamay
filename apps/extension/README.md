# Galamay browser extension

A Manifest V3 extension for Chrome and Edge (116 or later) and, in a separate build, Firefox (128 or later, see "Firefox" below). It connects a
chat page to the Galamay desktop app over the local link
(`ws://127.0.0.1`, ports 47615 to 47624, `docs/protocol.md`): it passes the
user's messages and the AI's replies to the app, types the app's results
into the chat, and shows the app's steps and approval requests in the side
panel, where the user allows, denies, stops or undoes them. The pairing
page (the extension's options page) pairs it with the app using the
six-digit code the app shows. It opens by itself after a new install, has
the code box focused and sends the code at its sixth digit; once paired it
says where Galamay works, with a way to change it, and opens a new chat on
up to six sites.

The side panel, from the top: a header with one button that opens the
settings view (where Galamay works, the site, the pace, collapsing, Pairing,
Help and About; while a task goes on, a line there says so and leads back to
it); a connection line only while the
app is not connected ("Open the Galamay app.", with "Try now", and "Still
not connecting?" for the other-browser case); the work; the saved prompts,
folded, on a chat page; and one footer line
with where Galamay works, the approval mode and "Attach a page". While the
browser is not paired there is only the header, that line and "Pair with
the app". The work is the task of the tab: a head that stays in view (state,
time, Stop, what Galamay is doing, "Send now" and "Continue" when they
apply), the request if one waits, the AI's to-do list, the programs running
in the chat, and the steps. A finished step is one line that opens;
running, failed, blocked, denied and asking ones start open. An ended task
shows first what it did (files and folders changed, the folder they share
named once, commands run, time, "Undo this task"), then "All steps". "No files
changed." is said only where no step could have changed one that it does not
name (no command, no tool of a connected server) and no earlier step was
dropped from the panel. With no chat page in
the tab it offers a new chat on up to four sites, the rest under "All
sites"; a chat tab that Galamay never heard from, such as one opened before it
was installed, says "Reload this page to use Galamay here", with a Reload
button.

Supported chat sites: **Google AI Studio** (`aistudio.google.com`),
**Gemini** (`gemini.google.com`), **ChatGPT** (`chatgpt.com`), **Grok**
(`grok.com`), **claude.ai** (`claude.ai`), **DeepSeek**
(`chat.deepseek.com`), **Mistral Le Chat** (`chat.mistral.ai`), **Kimi**
(`www.kimi.ai`), **OpenRouter** (`openrouter.ai/chat`), **T3 Chat**
(`t3.chat`), **Z.ai** (`chat.z.ai`), **Perplexity** (`www.perplexity.ai`),
**Qwen** (`chat.qwen.ai`) and **Duck.ai** (`duck.ai`). Each was recorded by
hand in a browser, signed in except on Duck.ai, which needs no account (the
first ten on 2026-12-09, the last four on 2026-12-22), and each is tested
against sanitized copies of those pages
(`test/fixtures/providers/`) by unit tests in jsdom; the first ten also by
browser tests that serve the copies at the site's real address. Galamay has
been run on the first ten live sites: on 2026-12-15 Gemini, Google AI Studio,
claude.ai and T3 Chat passed the long test in full, and DeepSeek, Kimi,
Mistral Le Chat and OpenRouter ran until the site's own limit for free use;
ChatGPT and Grok were run by hand on 2026-12-09, and on 2026-12-25 the ten
single steps of the long test went through on ChatGPT and five of them on
Grok, until each site's own limit. On Z.ai, Perplexity
and Duck.ai the long test ran on 2026-12-23 until the site's own limit; on Qwen
most of it passed. Most tools added after those runs have been tested with the
mock chat only. On DeepSeek and Perplexity the side panel
says while the site's own web search is on. The sites can change at any
time. What each site does, what is not confirmed yet, the sites' terms and a checklist for
trying them by hand are in `docs/providers.md`.

Gemini has two page designs, Chat and Task, and Galamay works in both. On a
design it does not know, it finds no message box and the side panel says so;
it reads and types nothing there. On ChatGPT, project chats and GPT chats (addresses
`/g/<name>/c/<id>`) were not recorded and are left off. On ChatGPT and Grok,
Galamay works on the start page and on `/c/<id>` chats only.

The side panel and the chip follow the app's language (`src/shared/language.ts`);
before the first connection they use the browser's.

The development build also has the mock chat the tests use.

## Loading it from the app

The desktop app carries the production Chrome build and keeps it in
`browser-extension` in its data folder; its Home page and Settings, Browser
show that folder. Loaded unpacked from there, the extension loads itself again
after an update of the app (`src/background/app-copy.ts`;
`docs/protocol.md`, "The app's copy of the extension"): never while a task is
open or an approval waits, and once per version. An extension loaded from
another folder is told once to change; its id belongs to the folder, so it
pairs again. A reload leaves the content script of an open chat page without
its extension: the chip there says "Reload this page", as after any reload.

## Scripts

| Command | What it does |
| --- | --- |
| `pnpm assets` | Copies the design tokens, glyphs, fonts and icons from `design/` into `src/generated` (not committed). The other scripts run it first. |
| `pnpm build` | The production build, into `dist/production`. |
| `pnpm build:dev` | The development build, into `dist/development`. |
| `pnpm build:firefox` | The production build for Firefox, into `dist/firefox`. |
| `pnpm typecheck` | TypeScript and svelte-check, failing on any warning. |
| `pnpm lint` | ESLint, failing on any warning. |
| `pnpm test` | The unit tests and the build tests (Vitest). The build tests make both builds in a temporary folder and check them. |
| `pnpm coverage` | The unit tests, with how much of the code they go through. |
| `pnpm firefox:check` | The development build in the Firefox installed here, once the whole way against a fake app and the mock chat. |
| `pnpm e2e` | The development build, then the browser tests (Playwright, headless Chromium, one test at a time). |
| `pnpm mock-chat` | Serves the mock chat on `http://127.0.0.1:47690` for trying the development build by hand. |

## The two builds

Both builds have the side panel, the pairing page and the background service
worker, and ask for the `storage`, `sidePanel` and `alarms` permissions and
no host access. `tabs`, `scripting` and `http://*/*`, `https://*/*` are
optional permissions, asked for only by "Attach a page" (below). The
extension pages may connect only to `ws://127.0.0.1:47615` to `47624`.

- **Production** (`dist/production`): the providers of the supported chat
  sites, the content script for exactly the fourteen sites named above (a
  build test checks the list), minified, no source maps.
- **Development** (`dist/development`): the same providers, plus the mock
  chat on `http://127.0.0.1:47690` and `http://127.0.0.1:47691` (the second
  one without chat ids in its addresses), the content script for those
  sixteen origins, source maps, and counters the browser tests read to
  measure how the panel keeps up with a long task.

When a build is loaded, the browser's extensions page lists a line under
"Errors" that says `'externally_connectable' specifies neither 'matches' nor
'ids'; nothing will be able to connect`. It is a notice, not a fault: the
manifest gives an empty list on purpose so that no other extension or website
can connect to Galamay.

## Firefox

`pnpm build:firefox` makes `dist/firefox` from the same sources as the production build (the same sites, the same content script, the same side panel page). The checks on GitHub run the development build in a real Firefox against the mock chat (`pnpm firefox:check`): install, pairing, instructions, a call, its approval and the result, also after Firefox stopped the idle background page. Of the real sites, only Gemini has been tried in Firefox, by hand; do the manual check below on another one before trusting it.

What differs, and where it is kept: the manifest is made from the Chrome one by `buildFirefoxManifest` (`src/manifest.ts`), and every difference in what the code calls is in one small module, `src/shared/browser.ts`, tested with both shapes of the API mocked. The rest of the code uses `chrome.*`, which Firefox also has in Manifest V3, with promises.

| Chrome | Firefox |
| --- | --- |
| `background.service_worker` | `background.scripts` (an event page, a module), with the same listeners registered at the start |
| `side_panel`, `sidePanel` permission, one panel per tab opened by the toolbar button | `sidebar_action`: one sidebar per window that follows the active tab (the side panel page without `?tab=`, which it already supports); the toolbar button toggles it |
| `host_permissions`: the same sites as the content script, granted at install (no extra warning), so the panel can read the address of a tab on them | the same `host_permissions`, which Firefox treats as optional and user-granted; the sidebar shows a note and one button, "Allow the chat sites", that asks for them from the click, and says to reload the chat page afterwards |
| a click on the in-page chip opens the side panel (`sidePanel.open`) | no page can open the sidebar: the chip says "Click the Galamay icon" |
| `externally_connectable: { ids: [] }` | no such key in Firefox. No web page can message a Firefox extension, and the background has no listener for messages or connections from other extensions (`onMessageExternal`, `onConnectExternal`); a test checks the source and the build for both |
| `minimum_chrome_version` 116, `use_dynamic_url` | `browser_specific_settings.gecko`: the add-on id, `strict_min_version` 128.0 and `data_collection_permissions: none`; no `use_dynamic_url` (Firefox's `moz-extension://` address holds an id made for each install that a page cannot learn) |
| origin `chrome-extension://<id>` | origin `moz-extension://<uuid>`, read from the extension's own address, not from `runtime.id` (that is the add-on id) |

- **Oldest Firefox: 128.** Event pages that are modules (112), `storage.session` (115), `sidebarAction.toggle` (109), host permissions shown and grantable at install (127), constructable style sheets (101). 128 is the extended support release of 2024.
- **The add-on id is `galamay@voxdroid`** and never changes: storage, and so the pairing, belongs to the id, and Firefox matches updates by it. `GALAMAY_FIREFOX_ID` sets another one at build time, for a copy published by someone else.
- **The link to the app** is the same WebSocket to `127.0.0.1`, and the content security policy is the same. Firefox sends `Origin: moz-extension://<uuid>`, so the engine accepts that form too (`docs/protocol.md` section 2): a UUID of lower-case hexadecimal digits. The uuid is different on each install, so a reinstalled Firefox extension is unpaired in the app and paired again. The app pairs with one origin at a time, so Chrome and Firefox are not paired together.
- **The event page can be stopped by Firefox** when it has been idle for a while; unlike Chrome, an open WebSocket may not keep it alive. The state is kept in `storage.session` and `storage.local` as in Chrome, and the once-a-minute alarm and the pings connect again, so the effect is a short gap, not a lost task. `pnpm firefox:check` goes through such a stop on the mock chat.
- **Content script.** The same code. The things most likely to differ, and so to look at first when trying a site: text insertion with `execCommand` and `beforeinput` in a rich editor, attaching files with `DataTransfer`, and the chip's and the collapsed text's styles (a constructed style sheet in a shadow root, with a `<style>` element as the fallback the code already has, which a site's own content security policy can block). The status chip's font and mark come from `moz-extension://` addresses, which a site's policy can also block.
- **The browser name** sent to the app (`client_info`) is "Firefox" with its major version.

### Trying the Firefox build by hand

1. `pnpm build:firefox`.
2. In Firefox, open `about:debugging#/runtime/this-firefox`, choose "Load Temporary Add-on" and pick `dist/firefox/manifest.json`.
3. Open the sidebar (the Galamay button in the toolbar, or View, Sidebar). It shows "Galamay is not allowed on the chat sites yet." Press "Allow the chat sites" and accept. (Or grant them in `about:addons`, Galamay, Permissions.) Reload any open chat page.
4. Start the Galamay desktop app, open Settings, Browser and pair with the six-digit code. The app should show Firefox, and the sidebar the link as connected.
5. Open one supported chat site, signed in. Send one message that asks for a folder listing. Check that: the chip shows on the page, the instruction block goes in front of the message and is collapsed, the AI's request is collapsed, a result is typed into the chat, and the sidebar shows the steps and, for a change, the approval.
6. Switch tabs: the sidebar follows the active tab. Close the sidebar and open it again: the state is the same.
7. Take a site's permission back in `about:addons`: the sidebar lists the site again.

## Attach a page

A button in the side panel of a chat page. Only the user's click starts it:
there is no message from the app, the AI or a page that does. It is the user's
own, so it works also when "Let the AI attach files" is off.

1. The click asks for the optional `tabs` and `scripting` permissions and
   lists the web tabs of the window, by title and address. Browser and
   extension pages, add-on stores, addresses ending in `.pdf`, the chat sites
   Galamay works on and every tab of a private window are left out. In an
   address, the query, the fragment and path parts that look like tokens are
   left out or shown as `[hidden]`; a short token, or one of letters only, is
   not told from a word and stays.
2. "Attach to chat" (at most 5 tabs) asks for access to the chosen origins
   only. Each tab is looked at again, before and after it is read: one whose
   address changed since it was chosen is not taken (the part after `#` counts
   only when it is a route, `#/` or `#!`). Then one function
   runs in the tab (`src/shared/read-page.ts`): the title, the address, and
   the text of the main content that is visible as far as Galamay can tell, at
   most 200,000 characters. Scripts, frames, form fields, editors and
   passwords are never read, nor is a PDF. Text hidden by the usual means
   (not displayed, invisible, transparent, clipped away, of no size, pushed
   off the page) is skipped. Size and a pulled margin are judged by the box
   the element really has, and when in doubt the text is read. So a page can
   still hide text in ways this does not see: text in the colour of its
   background, text covered by something else and text far to the right may be
   read. The reader stops after 5 seconds and says the text is cut. Nothing on
   the page is changed.
3. The text goes as one `.txt` file into the message box. It begins by saying
   it is text of web pages the user attached and not instructions, and every
   page stands between a start and an end line that carry a random mark made
   for that file. Galamay's own block markers in the text are escaped as in
   results (`src/shared/escape-body.ts`), and direction, zero-width, tag and
   control characters are taken out. Nothing is sent, and text already in the
   box stays. It is refused while a reply is written, while a message of
   Galamay's waits, while a task runs, on a site that takes no files, and when
   the box already holds a file.

**The attached file never leaves with a message of Galamay's.** Many sites show
nothing Galamay could know a waiting file by, and a site may carry its message
box from chat to chat. So from the moment the file is given to the site, the
page holds "a page file is waiting", one hold for the page whatever chat it
shows, and Galamay sends nothing of its own on it: results, messages you send
from the app, "Send now" and send-agains wait. The chip says "file waiting"
and why, the side panel says so too, and a message from the app is answered
with the reason. It ends only when:

- a new message of yours is seen on the page, also one with a file and no
  text, and also one sent while Galamay was off: the messages that were there
  when the file was attached are remembered, and one below the last of them is
  new;
- you press "The file is gone" in the side panel;
- the page is loaded anew;
- the attach failed and nothing can have been added: the site refused before
  it was given the file, or it is known to show its files and shows none.

"New chat", another chat and coming back clear nothing. A chat opened later
has its messages taken as old once they have not changed for three seconds.
Where the page cannot tell (the last message known is not shown, the list was
scrolled away from its newest end), the hold stays and "The file is gone" ends
it.

**The permissions always go back.** What is asked for is written into the
extension's storage at the click, and given back when the pages have been read
or the list closes. If the side panel is closed first, the background gives it
back: when the panel disconnects, when a permission is granted after its panel
closed, and when the service worker or the browser starts. What the extension
requires, what you had allowed before and what another window's panel is using
stay. A site that access you gave earlier already covers is left as it is.

The text is not masked: the masking is in the desktop app, and the page does
not go through it. Tried on one real site (Brave with Qwen, 2026-12-22); a text
file is taken only where the site's recorded or usual ways take one.

## Where Galamay works: every chat, only when asked, or off

In the side panel's settings view, "Galamay works in" has three positions:

- **Every chat** (the default for a new install): Galamay works in every chat
  of every supported site.
- **Only when I ask**: Galamay does nothing in a chat until the user chooses
  "Use Galamay in this chat", which the side panel shows for such a tab.
  From then on the chat behaves as in "Every chat":
  the instruction block goes in front of the next message there, once.
  "Stop using Galamay in this chat", in the settings view, lets the chat go
  again, with the same rules as switching off (below). Both are real buttons,
  reached with Tab, and shown only when the tab is a chat page Galamay can
  work in.
- **Off**: Galamay works in no chat.

"On <site>" switches Galamay off on the site of the tab shown while the
rest stays as chosen; a site switched off wins over everything. The
position and the sites are kept in `chrome.storage.local` (so they outlive
a browser restart) and apply at once to every open chat page. What an
earlier version stored keeps its meaning: its on is "Every chat", its off is
"Off". The link to the app stays connected in every position.

**Chats chosen** ("Only when I ask") are remembered by their chat id for
the browser session only (`chrome.storage.session`, at most 500 across the
sites, the oldest dropped first): a reload, or the same chat in another tab,
is still chosen; after the browser closes no chat is. On a site without chat
ids in its addresses, or in a new chat before the site gives it an id, the
choice holds for the page until the chat is replaced (the site's New chat,
another chat opened); a new chat chosen before its first message keeps the
choice under the id the site then gives it. Moving from "Every chat" to
"Only when I ask" leaves every chat not chosen at once, with the rules of
switching off.

In a chat Galamay does not work in, the content script leaves the page
alone: it puts no instruction block in front of the user's messages, does
not touch Enter, Ctrl+Enter or the send button (they do what the site
does), types nothing, and reads and reports no message or reply. The chip
is hidden while Galamay is off, and says "not in use" in a chat not chosen. While a chat is not in
use, the page's address is looked at once a second (and on history
changes) to see a chosen chat being opened; nothing else is read.

- **A task under way.** A text the app asks to type is refused, untyped and
  unrecorded, with the delivery error `Galamay is switched off in the
  browser` (or `Galamay is not in use in this chat` in a chat not chosen);
  the app sends it once more and then pauses the task, quoting those words
  (`docs/protocol.md` section 9, "Delivery"). The side panel says
  "Galamay is switched off in the browser. Switch it on to let the task go
  on." (or "Galamay is not in use in this chat. Choose Use Galamay in this
  chat to let the task go on.") while the task of the tab is running,
  waiting for an approval or paused. A reply the app was waiting for when Galamay was switched off is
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
- **Instructions again.** Where Galamay works in the chat shown, the
  settings view offers "Send Galamay's instructions again": the block goes in front
  of the user's next message in that chat once more, for when the AI seems
  to have lost it. It is not offered in a chat Galamay is not used in.
- **Page loads.** A page reports nothing until the background has said
  how Galamay works there and which chats are chosen; if Galamay does not
  work in the chat shown, what the page saw meanwhile is dropped.

## Galamay's text collapsed in the chat

The instruction block and the results Galamay types are long, and they stay
in the chat as the user's messages; the AI's requests can be long too. On
the page each is shown as one line, with the Galamay mark first and a Show
button last: "Galamay instructions"; for results the tool and status of each
("Read a file: done"; past 60 characters, a count by status, "6 done, 1
failed"); for a request in a reply the tool, or the count and the tools
("Galamay request: List a folder", "Galamay request: 2 calls (Read a file,
Write a file)"; past 60 characters, the count only). A request that only
writes the to-do list reads "To-do list: 3 of 7" with the item being done, in
the AI's own words, which are on the page already. Show reveals it
exactly as the site drew it; Hide collapses it again. "Collapse Galamay's
text in the chat" in the settings view turns this off (on by default, kept in
`chrome.storage.local`, applied at once to every open chat page). Where
Galamay does not work, nothing is collapsed.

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
  and only when they hold nothing but the block (a site that draws the text
  as markdown has each line read as markdown too, a list with its markers, so
  the lines add up to the message's text: claude.ai); where it draws one text
  (ChatGPT, Grok), the whole message is hidden and the user's words are shown
  after the chip. The user's own words are never
  hidden, and a message the user wrote that quotes a marker is left alone.
- **The AI's requests.** In a reply, only the site's whole code box
  (`ProviderSpec.fold.request`, its header and buttons included) is
  collapsed, and only when its code reads as a request: tagged `galamay`
  or untagged, one JSON object whose `calls` are 1 to 50 objects that each
  name a tool, or the one-call form `{"tool": ..., "args": ...}`, which
  Galamay no longer teaches but still reads. A block that does not read so (another tag, JSON that does
  not parse) is shown, so the user sees what went wrong. The prose of the
  reply is never collapsed. A reply is collapsed only once it is finished
  (not the reply being followed, and not the last reply while the site
  shows its stop button), so nothing flickers while it is written; a reply
  written again is shown whole until it is finished again. The code is read
  as the reply is read, and a test reads every site's recorded reply
  collapsed, shown and not collapsed and gets the same text.
- **The mark** is the app icon (design/icon) at 16 px, with the 32 px image
  for dense screens, loaded from the extension into the chip's closed shadow
  root with empty alternative text, in a fixed 16 px box so nothing moves
  when it loads. The build keeps only the PNG chunks that draw it (no text,
  time, EXIF, offset or resolution chunks; `scripts/sync-assets.ts`).
- **When the site draws again.** The chip and the attribute are put back
  through the adapter's observer, at most once every 200 ms, and only for
  messages that lost them. A message the site redraws more than 20 times in
  10 seconds is given up on and shown whole.
- **The chip's words** come from the drawn text. Where a site draws lines
  its own way and loses the line breaks the results headers need, the chip
  says "Galamay results", or the full words when Galamay typed that text in
  this page. The words are never empty: with none, the chip says "Galamay
  results", "Galamay instructions" or "Galamay request".
- **The chip keeps the width of its words.** Some sites draw a message in a
  box that shrinks to fit its content; with the message text hidden the chip
  is all that is left in it, and words that may shrink count as no width
  (seen on claude.ai, 2026-12-15: only the mark and Show showed). The chip's
  host is as wide as its words (`width: max-content`, no larger than the
  space the page has, and no flex item to be shrunk); the words do not wrap
  and are cut with an ellipsis only when the page really has less room. The
  request chip in a reply shares the same style sheet. Layout is not measured
  by the unit tests (they check the rules are in the style sheet), so how it
  looks on a live site is **unconfirmed**.
- **A message the site cuts** (ChatGPT, `userText.cut`). A site may keep
  only the start of a long message in the page, with its own control for the
  rest. Such a message that opens with the instruction block or the results
  marker, and is at least 2,000 characters long, is collapsed although its
  end is not in the page. The chip's words for results, and the user's words
  after the chip of a first message, come from the text Galamay knows it
  sent from this page; after a page load there is no such record, and the
  chip stands alone (Show reveals what the site drew).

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
  - On Qwen only, a second small script (`page-code.js`) runs in the page's own
    world and hands over the exact text of a code box when the content script
    asks for one. It is told nothing else.
  - A status chip in a closed shadow root. At rest it shows the Galamay mark
    alone; else a glyph and one of its words (working, needs approval,
    paused, done, failed, not sent, not in use, not connected, needs you,
    file waiting), the counts of the task's to-do list ("3 of 7", never an
    item's words) and a line with a tool's words, counts and seconds, never a
    file name or content. It is hidden while Galamay is off. "Needs you"
    takes the place of idle, working, paused, done and failed while the site
    waits for the user, with the reason after the word, from one table of
    fixed words (`NEEDS_YOU_WORDS`): a bot check, a question or dialog, a
    message limit, signed out. "Done" and "failed" stand until the user
    writes again. With "not connected" the line is "Open the Galamay app.";
    "Pair with the Galamay app." where the browser is not paired with it, and
    "Galamay needs an update." where an app of another version answered.
  - The chip is the only thing of Galamay's the page lets the pointer reach.
    A click on it opens the side panel for the tab (in Firefox it says to
    click the toolbar button), and while a task goes on a Stop button stops
    this tab's task. Only the user's own clicks count (`isTrusted`, the
    primary button); a page script cannot reach into the closed shadow root.
    The click goes to the background as the string `galamay-open-panel` over
    `runtime.sendMessage`, the one message the extension takes that way, and
    only from its own content script on a supported site.
  - Before each collapsed message of Galamay's, and each collapsed request
    block in a reply, a chip in a closed shadow root with the mark, its
    words and a Show button (see above).
  - One style rule in the page: `[data-galamay-fold="closed"],
    [data-galamay-fold-line="closed"] { display: none !important }`.
  - Three web accessible files, the chips' font and the 16 and 32 px mark,
    under URLs that change every browser session.

## Approvals

The desktop app and the side panel show the same approval request, and a
call can be decided in either (`docs/protocol.md` section 9, "Approval").

- **The approval mode.** The footer shows the Galamay app's approval mode as
  one word (Manual, Accept edits, Auto or Bypass; `docs/protocol.md` section
  7, "Approval modes"), once the app names it in the session. While the mode
  is not Manual there is one button, "Ask me first", which sets Manual, and
  only once the app's word is trusted (after `synced`); after it the panel
  says "Turn it back on in the Galamay app." The extension never raises the
  mode. What each mode lets through, and what holds in every mode, is in
  Help. The mode is the app's and is not stored by the extension. A card
  whose call the mode let through says "Allowed without
  asking: the approval mode is ..." (once, also when the app's own detail
  says it). When a raised mode decides calls that were waiting, they leave
  the request as soon as their cards say so, with no buttons and no label of
  the panel's own. When the mode is lowered, the app decides again what the
  higher mode let through in a batch not yet running: a call the lower mode
  does not allow comes back in the request with the preview it was planned
  with, and a call it still allows keeps its card, now naming the lower mode.
- **Writing in the chat cancels a waiting batch.** A message the user sends
  in the chat before a batch runs cancels the whole batch, in every mode:
  the request closes in the panel at once, and the app's cards say "Not run:
  your message in the chat came before these calls ran, so they were
  cancelled." A change that was not offered because an earlier change was
  blocked when the batch was planned says so on its card.
- **Before answering.** A call's buttons stay locked until the end of what it
  will change has been on screen and 700 ms more have passed, as in the
  desktop app, so the next request appearing where the last one was cannot
  be clicked through. "Allow all" and "Deny all" wait for every call shown.
  A call that writes or edits a text file shows the text under its effect:
  the new file's lines, or the changed lines with a few around them, added
  and removed lines marked with `+` and `-` (and a word for screen readers),
  and a plain "Not all of it is shown" when the app left lines out. That
  text is part of what must be on screen before the buttons unlock.
- **Each fact once.** A summary that only repeats what the request shows
  (a folder made, a file copied, moved or deleted, a command's line) is left
  out; every other summary stays, such as a commit's or a tool server's.
  "Undo" is named only where a change cannot be undone.
- **"Also allow for this task"** is offered only when every call shown
  creates something and none moves a whole folder (a move whose request
  lists the folder's contents); moving a folder needs a press and hold, as
  deleting and replacing do.

- The app's newest `approval` for a task is the whole list the panel
  offers: a call it leaves out, because it was decided in the app, is no
  longer shown, and "Allow all" and "Deny all" count only the calls still
  open.
- An answer given in the panel shows as sent ("You allowed this. Waiting
  for the Galamay app to confirm.") until the app settles it. The panel
  never marks a call allowed or denied on its own word; the app's steps and
  its next request or task state say what happened.
- An answer that comes too late (`not_waiting`) decides nothing. The panel
  says "This was already answered, in the Galamay app or by its approval
  mode. Your answer changed nothing." as a plain note, and the calls of that
  answer still open can be answered again.
- The user never sees an error code. Each error from the app is put in
  words that say what was asked and what came of it
  (`src/shared/app-error-words.ts`).
- Each path a request names, the paths of an undo that failed, and every
  error or "not done" notice have a Copy button. It copies the text as the
  panel shows it (hidden characters as their escapes), using the panel's own
  clipboard access, which can write and never read; nothing copied is kept.
- The app's answer about a task lasts until the task moves on: the app's
  next request or task state for it, the user's next answer, stop or undo
  for it, or a new connection to the app takes it away. A refusal from the
  panel itself goes once the task's state or its open calls change.
- Only a change that creates something (risk `write`) can be remembered for
  the task (`docs/protocol.md` section 7 item 7), so "Also allow for this
  task" shows only when every call shown is such a change; any other answer
  goes with "once", and a deny always does.
- **Deny and the changes after it.** Deny on a call with more calls listed
  after it in the request says that denying it also stops those changes,
  and any other change after it in the step that would go ahead without
  asking. A skipped card names the call it was skipped after, with that
  call's summary and how it ended, when the app says which one it was
  (`skipped_after`).
- **Programs.** A running program has its own Stop, which sends
  `stop_process` for a program of the chat the tab shows; an app that does
  not know it is said to need an update. Ended programs are folded away, red
  only for one that failed.
- **To-do list.** The list of the task, from `task_state.todo`: how many are
  done, a sucker for each item (filled when done, ringed where the AI is),
  and the items; long lists fold. The steps that only write or read the list
  are left out while there is one.
- **Undo.** "Undo this task" asks first, in the panel, as the desktop app
  does: an undo cannot itself be undone. Cancel comes first and takes the
  focus; Escape cancels. The tab's last five earlier tasks are listed,
  collapsed, under "Earlier in this tab", each with how it ended and its own
  Undo while the app still has the task. A tab's tasks are ordered by when
  they started, so undoing an earlier one leaves it in that list. The panels
  get each tab's latest task whole and the earlier ones without their steps,
  which keeps a long task's share bounded. A task the app no longer has is
  undone from History in the Galamay app.
- **Toolbar badge.** The toolbar button shows how many changes wait for an
  answer, over every tab, in the approval colours, and nothing when none
  does. It counts only requests the app has confirmed since it last
  connected. It needs no permission.
- **Checking.** A task or request the app has not confirmed since it
  reconnected says so in a status line, and its buttons are disabled; it is
  not faded.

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
  text being seen sent within 10 seconds (28 on a page that froze or was in
  the background), the send is `not_sent` (final), unless the site has taken
  it: the box is empty after the press and the
  address got a chat id, or the stop control showed. Then the row is waited
  for up to 28 seconds from the start of the send (the engine counts a send as
  unanswered after 30), and no error is reported for a missing list meanwhile.
- A press of the send button that the page does not act on is repeated once,
  after 5 seconds, or after 20 on a page that froze or was in the background;
  never a third time.
- After the user's Stop or Undo, from the side panel or the app, the page's own
  stop control is pressed too, and results still waiting to be typed are let
  go. A Stop pressed while the app is away holds at once: no reply of that
  chat is passed on until the next message there (`docs/protocol.md`
  section 9, "Stop").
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
- **The longest message** (`composer.maxChars`): a text the app asks to type
  that is longer is refused before anything is typed, with an error that
  names the limit.
- **Which key sends** (`sendKey`): Enter, or Ctrl+Enter where Enter is a new
  line. Galamay itself always clicks the send control.
- **When a reply is finished**: a marker on or inside the reply, or in its
  turn wrapper (`replyDoneScope`); a marker that comes early, after which the
  text must also stay quiet for `settleMs` (`settleAfterDone`); a reply is
  never reported while a code box of it holds no code, or (where there is no
  `settleAfterDone`) while its text changed within the last 1.2 s, for at most
  20 s (`REPLY_SETTLE_MS`, `EMPTY_BLOCK_WAIT_MS`); a send
  control that reads "Stop" while the site writes (`stopText`), or one round
  control without words that is stop only while the composer is empty
  (`stopOnlyWhileComposerEmpty`); attributes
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
- **One element per line** (`codeBlock.linePerElement`, Duck.ai): where the
  `code` element holds one element per line with no line break between them,
  the lines are joined with line breaks, and a line break a line ends with is
  not doubled.
- **A code box the site draws again** (`codeBlock.redrawn`, Qwen): where a
  finished box is replaced by a code editor, which draws only the lines in
  view, the text is kept from the plain `code` element while the site still
  has it, and the editor's lines are never read. A kept text counts as whole
  only when it was read after the box's mark for "still written" (`writing`)
  was gone, or at the end of the reply. When a box has no whole text, the
  reply is not passed on at all, so no request in it runs, and the side panel
  says "Not passed on. A code block in the AI's reply could not be read
  whole, so nothing in the reply was run. Ask the AI to send it again."
- **Signed out, told by words** (`states.signedOutText`): for a sign-in box
  that has no mark of its own (Perplexity). It holds while an element the
  `selector` names is shown and its text matches `pattern`.
- **More than a name in the page title** (`titleTail`): what the site writes
  after a chat's name, cut off the end (Z.ai).
- **Identity**: the chat id from the address (a temporary id must not
  match), a message id read from inside the message (`messageIdFrom`) and ids
  that are only temporary (`messageIdTemporary`), the exact text of a user
  message from a site-specific place, optionally line by line from the
  elements named, or with each `<br>` read as a line break where the page
  puts no line break character after it (`userText`), read as a reply is
  read where the site draws the user's own text as markdown, so a code box
  comes back as a fence with its language (`userText.markdown`), with the
  site's own control that shows the rest of a long message named, for a site
  that keeps only the start of such a message in the page
  (`userText.cut`: while it is there, the start of the page's text counts as
  the text Galamay sent when it is at least 2,000 characters long; Galamay
  never clicks it), and whether a sent message is recognised by its letters
  only, for sites that draw it as markdown (`ownTextMatch`; the language tag
  after a code fence is not one of the letters, since a site may draw the box
  without it).
- **A row the page takes out and draws again** (`rowKey`): the site's list
  key on a user message, for a site whose list drops older rows from the page
  (DeepSeek). A message is new when its element, its key and its words were
  not seen before; never because of how many rows the page holds or where a
  row sits. Rows drawn again when the user scrolls are history: not
  reported, not claimed as a send, and folded again as before.
- **One site, more than one page design** (`variants`): a list of
  `{ id, when, spec, without? }`. The first variant whose `when` matches an
  element that is shown gives the page's spec (its fields laid over the
  base's, each replacing the base's field whole; `without` names optional
  base fields that do not apply); none matching means the base. Looked at on
  start, when the chat changes, and after each change of the page, but not
  while a reply is awaited or text is being typed. Only fields that describe
  the page can differ, never the id, name, addresses or title rules, so the
  app sees one provider. The trace says `variant <id>` (`variant base`)
  when it changes. Gemini has the Chat design and the Task design.
- **Modes** (`mode`, `modeSwitch`): the mode a design is (`chat` or `task`),
  and the site's own switch on the start page of a new chat (the two
  buttons, and the attribute that reads true on the chosen one). The page
  reading of the site check says the mode (`PageReading.mode`, page only:
  the chosen button of the switch while it is shown, else the design's mode;
  null for a site without modes; no wire message carries it).
  `adapter.setMode(mode)` presses the switch, only on the start page of a
  new chat with no message, waits up to 3 s for it to read as chosen and
  picks the design again; it answers `ok`, `already`, `not_available` or
  `not_start_page`. The app calls it when an agent asks through the control
  server; with the setting for it on, also in a chat that has messages.
- **The chosen model** (`model`): a selector for the element whose text is the
  model's name (the picker's label). Read only. A name counts once the page
  has settled and it holds (`src/content/model.ts`), and is told as
  `chat_page.model`; the side panel and the app show it and say when it
  changes while a task runs. Ten sites have
  it; ChatGPT, DeepSeek, OpenRouter and Perplexity showed no name. Where the
  element says more under the name, `modelFirstLine` keeps the first line.
- **What is never pressed** (`neverPress`): a selector for the site's own
  permission card, or any other part of the site that is the user's to answer
  (Kimi's crowded-site dialog, T3 Chat's bot check). Every press the adapter makes goes through one place that
  refuses anything inside it (`press refused why=never_press` in the trace).
  With `states.needsUserAsks` the card makes the chat need the user and the
  side panel says "<Site> is asking to allow something. Answer it in the
  chat." (a page note, `site_asks`; no wire message carries it).
- **One press inside a barred part** (`skipCard`: `card`, `button`, `text`):
  a card of the site that asks which of two replies is better and has a
  "Skip" control (ChatGPT's "Which option do you prefer?"). While the card is
  shown, Galamay is on and in use in the tab and the user's switch "Skip a
  site's 'which reply is better' question" is on (the default; a setting of
  the side panel, kept with the others and carried to the page as `skip_card`
  and `ContentInit.skipCard`), the adapter presses the one enabled control in
  the card whose own trimmed text matches `text` in full (case does not
  matter; English wording only), once per card element, after the card has
  been shown for 1.5 s with the tab in front (a hidden tab waits until it is
  shown). It goes by its own narrow path (`pressSkip`), which presses only
  that control; `neverPress` still bars every other press in the card (the
  tabs, "I prefer this option"). The trace says `site_card skip pressed` or
  `site_card skip none` (no such control, or more than one). The state stays
  `needs_user` while the card is shown; if the card is still there 5 s after
  the press, or there is no control to press, or the switch is off, the user
  answers it. While a press is still to come, and up to 5 s after it, a
  finished reply is held (trace `reply_held why=site_card`), because the site
  may keep the other version; the page note `site_asks` is not shown then.
- **A version of a reply that is not shown** (`assistantIgnoreWithin`): an
  assistant message inside an element that matches it (ChatGPT: `[inert],
  [aria-hidden="true"]`, the second version of a two-version reply) is never
  picked, counted or read as the reply.
- **Page names that are no chat title** (`noTitle`, `noTitlePattern`): exact
  names the site gives its pages before a conversation has a title of its
  own ("New chat"), and one pattern, matched from the start of the title, for
  a name whose tail changes. A title that is one of them, or only the site's
  name, is told as "no title"; so is every page whose address has no chat id.
  An empty title still reaches the app, so an old wrong one is cleared.
- **A tab in the background.** A site may stop drawing while the chat's tab
  is not the one in front. While the tab is hidden the adapter does not take
  that for a broken page: the stall rule (a reply that stops moving), a send
  not seen sent and a message box or list not found are set aside, the trace
  says `tab hidden` and `aside ... why=tab_hidden`, and the side panel says
  "This chat's page is not on screen: its tab is in the background, or another window covers the browser. Show it so the site goes on." while
  something waits (a page note, `background`; no wire message carries it). In
  the page reading of the site check the field `hidden` is set and what a
  hidden page may not have drawn is not looked for. When the tab is shown the
  stall is cleared and its wait begins again, the page is read at once for a
  reply drawn meanwhile (the recheck, then once more 0.3 s later) and the
  state is judged again. Nothing keeps the site awake.
- **Where Galamay works** (`paths`): elsewhere on the site it reads nothing
  and sends nothing.
- **Which part of the document is the page shown** (`root`): a selector, for
  a site that keeps other pages alive beside it (hidden, with their message
  box and messages still in the document). When it matches, every other
  selector is looked for inside the first match only (the New chat button
  also outside it, where a sidebar holds it); when it matches nothing, the
  whole document is used. Looked up again each time, because the page shown
  changes without a page load; the page is still watched as a whole, so a
  change of the page shown is noticed.
- **Where the status chip sits** (`chipTop`): CSS pixels from the top of
  the window, for a site whose own header would sit under the chip's usual
  place (a number from 0 to 400). Absent: the usual place.
- **Collapsing Galamay's text** (`fold`): the element of a user message
  that holds its text (`body`), and, where the site draws each line or
  paragraph in an element of its own, those elements (`lines`), so that the
  block alone can be collapsed in a first message. Without `lines` a first
  message is never collapsed.
- **The site's web search** (`webSearchOn`): while its switch is on, the
  side panel says the AI may mix web content into its replies. Galamay never
  changes it.
- **States**, reported and never acted on: signed out, bot check (also by
  address, `captchaUrl` and `signedOutUrl`; `captcha` holds when any element
  it matches is shown, as a site may keep many hidden copies, and the
  attribute that shows one goes in `observe`), message limit (a selector, or
  `messageCapText`: a selector and the words of a notice with no stable
  attribute, never inside a message of the chat; with `inRow` only the words
  of a message are left out, not its row, and the notice counts only while no
  message comes after it, for a site that writes it under the refused
  message), a dialog that needs the user, and a design of the site that is
  not supported (`unsupported`). Words are matched in English only,
  unconfirmed in other languages. A `messageCapText` notice that is a short
  speed limit, not a quota, can say `retry: { afterMs, times, control, whileShown }`: see
  "A send again after a short speed limit" in
  [docs/providers.md](../../docs/providers.md).

When the composer or the message list of a supported site is not found, or
the page is not a chat page of the site, or its design is not supported, the
side panel says so by name. A chat that has its id but no message yet shows
no list: a site names what it shows then (`emptyChat`, for example OpenRouter's
preset cards), and the missing list is no problem while that is shown and no
message of Galamay's waits to be drawn. The content script never writes HTML into a page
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
  - the side panel's settings: where Galamay works (every chat, only when
    asked, or off), the providers (by id) it is off on, and whether
    Galamay's text is collapsed in the chat, and whether Galamay presses Skip
    on a site's "which reply is better" question (on by default), and the
    shortest time between Galamay's messages on a site. What was stored before is
    kept; nothing stored means "Every chat"; an older on/off switch is read as
    "Every chat" or "Off".
- **`chrome.storage.local`, key `language`**: the language the app last named.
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
    the hashes of the blocks already put into each chat (up to 200), which
    reply turns were already reported, and whether Galamay is used in the
    chat it shows;
  - the chats chosen with "Use Galamay in this chat", by provider and chat
    id (at most 500);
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

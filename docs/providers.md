# Chat providers

Galamay works inside AI chat sites through the browser extension. Each site
is described by one data object, a `ProviderSpec`
(`apps/extension/src/providers/`), which the shared adapter reads; what a
spec can say is in the extension's
[README](../apps/extension/README.md#what-a-provider-spec-can-say).

This file says which sites are supported, how far each is tested, what is
known not to work, and how to check a site by hand.

## Supported sites

| Site | Address | Chat pages | Level of testing | Attaching files |
| --- | --- | --- | --- | --- |
| Google AI Studio | `https://aistudio.google.com` | `/prompts/...`, with or without `/u/<n>/` | Fixtures and browser tests; observed by hand on 2026-12-09; failed when run live that day, fixed since; the long live test passed on 2026-12-15 | Generic; a picture and a text file read back by the AI on 2026-12-25 |
| Gemini | `https://gemini.google.com` | `/app`, `/app/<id>`, with or without `/u/<n>/` | Fixtures and browser tests; observed by hand and run live on 2026-12-09; the long live test passed on 2026-12-15 | Generic (not yet confirmed live) |
| ChatGPT | `https://chatgpt.com` | `/`, `/c/<id>` | Fixtures and browser tests; observed by hand and run live on 2026-12-09; on 2026-12-25 the ten single steps of the long test went through, until the site's own limit | Generic; a picture and a text file read back by the AI on 2026-12-25 |
| Grok | `https://grok.com` | `/`, `/c/<id>` | Fixtures and browser tests; observed by hand and run live on 2026-12-09; on 2026-12-25 five of the ten single steps of the long test went through, until the site's own limit | Generic (not yet confirmed live) |
| claude.ai | `https://claude.ai` | `/new`, `/chat/<id>` | Fixtures and browser tests; observed by hand and run live on 2026-12-09; the long live test passed on 2026-12-15 | Recorded (paste), then generic; a picture and a text file read back by the AI on 2026-12-25 |
| DeepSeek | `https://chat.deepseek.com` | `/`, `/a/chat/s/<id>` | Fixtures and browser tests; observed by hand on 2026-12-09; run live on 2026-12-15 until the site's own limit for free use | Generic; a picture and a text file read back by the AI on 2026-12-25 |
| Mistral Le Chat | `https://chat.mistral.ai` | `/work`, `/work/<id>` | Fixtures and browser tests; observed by hand on 2026-12-09; run live on 2026-12-15 until the site's own limit for free use | Generic; a picture and a text file read back by the AI on 2026-12-25 |
| Kimi | `https://www.kimi.ai` | `/`, `/chat/<id>` | Fixtures and browser tests; observed by hand on 2026-12-09; run live on 2026-12-15 until the site's own limit for free use | Generic (not yet confirmed live) |
| OpenRouter | `https://openrouter.ai` | `/chat`, `/chat?room=<id>` | Fixtures and browser tests; observed by hand on 2026-12-09; run live on 2026-12-15 until the site's own limit for free use | Recorded (paste; not yet confirmed live), then generic |
| T3 Chat | `https://t3.chat` | `/`, `/chat/<id>` | Fixtures and browser tests; observed by hand on 2026-12-09; the long live test passed on 2026-12-15 | Refused by the site for non-subscribers (its own page says so); the generic chain tries and reports the refusal |
| Z.ai | `https://chat.z.ai` | `/`, `/c/<id>` | Fixtures and unit tests from a recording of 2026-12-22; a first task (list, write, read back) went through on the site the same day; the long test on 2026-12-23: five calls in one reply passed, then the site's daily quota for free use ended the 600-line read at line 493 | Generic (not tried) |
| Perplexity | `https://www.perplexity.ai` | `/`, `/session/<id>` (`/search/new/<id>` between them) | Fixtures and unit tests from a recording of 2026-12-22; a first task (list, write, read back) went through on the site the same day; the long test on 2026-12-23: five calls in one reply and the 600-line read passed, then the site's own limit for free use after four of the ten single steps | Generic (not tried) |
| Qwen | `https://chat.qwen.ai` | `/`, `/c/<id>` (`/c/new-chat` between them) | Fixtures and unit tests from a recording of 2026-12-22; first runs on the site the same day found that code was read too early; corrected, a first task went through; the long test on 2026-12-23: five calls in one reply and ten single steps passed; the 600-line read stopped at a long result; corrected and run again the same day, on a computer at full load: two long results and a pair of single lines went through, nothing was sent twice (the AI asked for lines 300 and 600 by themselves instead of reading every part) | Generic; a picture and a text file read back by the AI on 2026-12-25 |
| Duck.ai | `https://duck.ai` | `/`, `/?chatID=<id>` | Fixtures and unit tests from a recording of 2026-12-22; first tasks went through on the site the same day; the long test on 2026-12-23: five calls in one reply passed, then the site's daily limit for free use during the 600-line read | Generic (not tried) |

**New-chat addresses.** Each site's spec names one address that starts a new
chat, `newChatUrl`, taken only from the paths in the table above. The
extension sends the list (`id`, name, origins, address) to the app once the
link is proven (protocol section 3, `sites`), and the Sites screen of the app
opens a new chat there in the default browser. The app asks by site id only
and keeps no list of its own. The extension and the app both refuse an
address that is not `https` on one of the site's own origins.

| Site | New-chat address |
| --- | --- |
| Google AI Studio | `https://aistudio.google.com/prompts/new_chat` |
| Gemini | `https://gemini.google.com/app` |
| ChatGPT | `https://chatgpt.com/` |
| Grok | `https://grok.com/` |
| claude.ai | `https://claude.ai/new` |
| DeepSeek | `https://chat.deepseek.com/` |
| Mistral Le Chat | `https://chat.mistral.ai/work` |
| Kimi | `https://www.kimi.ai/` |
| OpenRouter | `https://openrouter.ai/chat` |
| T3 Chat | `https://t3.chat/` |
| Z.ai | `https://chat.z.ai/` |
| Perplexity | `https://www.perplexity.ai/` |
| Qwen | `https://chat.qwen.ai/` |
| Duck.ai | `https://duck.ai/` |

Opening the address signs nothing in and chooses no model: the site does
what it does for a visitor, and the user signs in and picks a model there.

Attaching files (files a connected server returns, an image or file the AI asks for, and long results when the user turns that on; protocol section 3, "Attachments" and section 6, "Files in the chat"): a **recorded** way is one a recording shows, tried first; **generic** is the chain in `src/content/attach.ts` (the site's file input, then a paste, then a drop, each once; a file counts only when the page shows it next to the composer and no error turns it down). The chain is tried on every site, after a recorded way that did not work. When nothing takes every file, nothing is sent and the app is told what was tried. After a second failure over files the AI asked for, the app sends the results without them and tells the AI that it has not seen them; a long result sent as a file goes as text instead. The table says on which sites attaching was seen live. A provider's spec may say `attach: 'none'` when a site has no way to take a file at all: nothing is tried, a send with files fails at once with the words that name the site, and the app is told with `chat_ready.can_attach: false`, so the AI hears that attaching is not possible there before it asks. No site is marked that way today.

Not recorded: Microsoft Copilot.

### What "level of testing" means

- **Observed by hand.** On 2026-12-09 the first ten sites were used by hand in a
  signed-in browser (Z.ai, Perplexity, Qwen and Duck.ai on 2026-12-22, Duck.ai
  without an account), in up to three rounds: prompts were sent, and the
  page's structure, its timings and how its composer takes text were
  written down. Sites change their pages often; nothing here says a site
  still looks the same today.
- **Run live.** Later on 2026-12-09 Galamay itself was run by hand on
  Gemini, ChatGPT, Grok, claude.ai and Google AI Studio, with a paired app. On Gemini, ChatGPT, Grok and
  claude.ai it worked. On AI Studio it did not: the user's message was never
  recognised as sent (see the AI Studio section), so the instruction block
  went in front of every message and no reply was passed on. That is fixed
  and covered by tests built from what the live page did, and the long live
  test of 2026-12-15 passed on AI Studio too.
- **Fixtures.** Pages under `apps/extension/test/fixtures/providers/<site>/`
  rebuilt from that structure, with every private detail removed and every
  id made up. Unit tests (jsdom) read them: the exact text of each code block
  byte for byte, the end of a reply, the chat id from addresses, and the
  page states.
- **Browser tests.** Playwright loads the development build in Chromium and
  serves the fixtures at the site's real address by request routing, so the
  extension's match patterns, origin checks and content script run as they
  would on the site. No request reaches the real site.

There is no automatic test against a live site, and there will not be one:
it would need an account and would act on it. Check a site by hand with the
list at the end of this file after any change, and whenever a site looks
different.

In the tables below, **Recorded** means a recording showed it;
**Unconfirmed** means no recording showed it, and the value is a reasoned
guess that has to be checked on the site.

## Terms of service

Each of these sites has terms of use, and they restrict automated access in
different ways. Galamay types into the chat page the user has open and reads
the replies shown there, in the user's own signed-in browser, but it is still
software acting on the page. Whether to use it with a given site is the
user's decision; read that site's terms first.

## Google AI Studio

**Terms and data.** Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI
asked for) goes to Google like any message you write.

Google's
[Gemini API Additional Terms of Service](https://aistudio.google.com/docs/terms)
(shown as effective March 23, 2026; read for this document on 2026-12-09)
say this about unpaid use of Google AI Studio and the Gemini API:

- Google uses what is sent and what comes back to improve its products.
- Human reviewers may read, annotate and process it, after it is
  disconnected from the account.
- Users are told not to submit sensitive, confidential or personal
  information.

The same does not apply to paid use, meaning an account with an active
Cloud billing project or a Workspace enterprise account. It also does not
apply to users in the European Economic Area, Switzerland or the United
Kingdom. In both cases the data terms for paid services apply instead.

For Galamay this means that on unpaid use, the file names, file content and
results Galamay types into the chat are covered by these terms. Grant
Galamay only folders you would accept a person reading. Terms change: check
the current page before relying on this.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/prompts/...`, with or without `/u/<n>/`; elsewhere (library, apps, docs) Galamay reads nothing | Recorded routes |
| Chat id | Temporary chats never get one: the address stays `/prompts/new_chat`. Conversations are told apart by the New chat button and by leaving the page | Recorded |
| Chat id of a saved prompt | `/prompts/<id>`, matched by `^/(?:u/\d+/)?prompts/(?!new_chat)([A-Za-z0-9_-]{10,})` | **Unconfirmed**: saving to Drive was declined in every round |
| Composer | `ms-prompt-box textarea[formcontrolname="promptText"]`; the value set through the element's setter plus an `input` event | Recorded: exact with 5 lines and with 12,149 characters; Run enabled about 60 ms later; no attachment |
| Send | Enter is a new line; Galamay clicks Run. A user's Ctrl+Enter is a send | Recorded |
| Stop | The Run button reads "Stop" (with the icon name `progress_activity`) while the model writes | Recorded |
| Message list | `div.chat-session-content`, which exists only after the first send | Recorded |
| User and model turns | `ms-chat-turn` with a `.user` or `.model` container; thought turns (`.activity-trace-turn`) are not replies | Recorded |
| A new user turn | Drawn first with only its menu icon (its text is then "more_vert"); the prompt chunk with the sent text comes 20 to 150 ms later. Until the chunk is there, the turn has no text yet and is looked at again; it is never read from the rest of the turn | Seen live on 2026-12-09; this was why AI Studio failed live |
| Sent text recognised | User turns are drawn as markdown: a sent text is matched by its letters and digits. A code fence in it is drawn as a code box whose header (icon names and the language) is left out; the text Galamay is sending is also matched when only letters markdown drops (the fence tag, a link's address) are missing | Seen live on 2026-12-09 for the instruction block's example code; the results case is covered by tests only |
| A thought turn marked late | Whether `.activity-trace-turn` is there from the moment the turn appears. If it comes later, Galamay leaves that turn and follows the reply after it | **Unconfirmed**; covered by a test |
| End of a reply | The model container gains `has-response-feedback` when Run is back, while the text is still typed out for about 1.1 s more, so the reply ends when Run is back, that marker is there and the text has not changed for 3 s | Recorded timings |
| Code blocks | `ms-code-block[data-test-language]` keeps the tag; the code is `pre > code` exactly | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | `<br>` inside a paragraph | Recorded |
| Lists | List markers are drawn by CSS and are not in the text; each item is wrapped (`ul > ms-cmark-node > li`). Galamay writes `- ` and `1. ` itself | Recorded |
| Inline code | `span.inline-code`, read in backticks; the reply has no `code` element | Recorded |
| Icon words | Icon names (edit, more_vert, thumb_up, thumb_down) are text in the turn; buttons, `mat-icon` and icon spans are left out | Recorded |
| Drive dialog after the first run | `mat-dialog-container`: reported as needing the user, never clicked | Recorded |
| Status chip | Set 68 px from the top of the window (`chipTop`), because the page's own header, with its token counter, sits under the usual place | Seen live (2026-12-15) |
| Paid-tier gate (`ms-payment-gate-view`) | Not used as a message-limit state | **Unconfirmed**: present but hidden in the page, never seen active |
| Signed out, bot check | Not mapped | **Unconfirmed**: an unknown account index redirects to a signed-in account, and no one signed out to look |

Known limits:

- Labels are matched in English where no other mark exists (the New chat
  button). The Stop state is also told by the icon name, which does not
  depend on the language.
- Turns scrolled out of view are emptied by the page. Galamay follows the
  newest turns, which stay drawn; older replies are never read again.
- Every turn can be edited or run again in place. A reply written again is
  reported with the turn it replaces, never as a new one.

## Gemini

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/app` and `/app/<id>`, with or without `/u/<n>/`; elsewhere Galamay reads nothing | Recorded routes |
| Chat id | `/app/<16 hex>`, 1.6 to 3 s after the first send, without a page load | Recorded |
| Composer | Quill editor, `rich-textarea .ql-editor[contenteditable="true"]` (not the `.ql-clipboard` beside it) | Recorded |
| How text goes in | The browser's text insertion in one call; if that does not read back exactly, the same one line at a time with a new paragraph between lines; then a paste of at most 12,000 characters | Recorded: all three exact with 12,149 characters and 149 line breaks, no attachment; a paste lands about 30 ms after the event; an `insertText` input event inserts nothing |
| Send and stop | One slot: the send button (label "Send message") exists only while the composer holds text; the stop button (label "Stop response") while the model writes | Recorded |
| Message list | `infinite-scroller.chat-history[data-test-id="chat-history-container"]`, present on an empty new chat | Recorded |
| User text | Read from the visible lines; the hidden label that repeats the text after "You said" is left out | Recorded |
| End of a reply | `message-actions` appears in the reply in the same change in which Stop goes, about 300 ms after the last text change | Recorded timings |
| Code blocks | `code-block`, code `pre > code` minus the one line break the site always adds | Recorded and checked byte for byte (P1, P2, P4) |
| Language tag | **Lost.** The site shows "Code snippet" for an unknown tag such as `galamay` and keeps it nowhere; Galamay writes such a block as an untagged fence, which the engine accepts when it holds calls. A known tag ("JSON") is read from the label | Recorded |
| Line breaks | Kept as line breaks inside one paragraph | Recorded |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced in any round |
| Older turns of a long chat | Never taken as new messages | **Unconfirmed**: a four-turn chat had all turns drawn and loaded nothing more on scrolling up; a long chat was not tried |
| Signed out | A guest can chat in the Chat design, and a task goes through (a list, seven changes, the answer). The next message, the fourth of the chat with the two results, was not sent: a dialog "Sign in to keep chatting" with "Not now" and "Sign in" lay over the page. Galamay tells it as signed out, on the page and in the side panel, and never presses the dialog's buttons | Seen live, 2026-12-24, in English; whether the limit counts messages or something else **unconfirmed** |
| Bot check | Not mapped | **Unconfirmed**: none seen |
| Trusted Types | Galamay writes no HTML into pages on any site | **Unconfirmed** whether enforced here: the page has a nonce-based policy, and no probe was made; assumed enforced, as on AI Studio |

### Two designs: Chat and Task

Gemini's start page has a two-way switch above the composer, Chat and Task
(`gem-segmented-button`, `data-value` 0 and 40, each with a button that
reads `aria-pressed`). A chat started as Task is drawn in a different
design. The table above is the **Chat design**. The **Task design** was
recorded on 2026-12-15 from three saved pages only (the start page with the
switch, a Task start page, a Task chat of ten turns), so **nothing of it was
seen live**. It is one provider: Galamay picks the design while the Task
composer is shown (a variant of the spec; the trace says `variant task`)
and reads the Chat design otherwise. The app does not see which design a
chat is in.

**Since 2026-12-25 a Task chat uses the Chat design.** On the live page, signed in
to a free account, a Task chat was drawn with the same message box, messages and
reply buttons as a Chat, so the table above holds for it. `chat-window` has the class
`is-remy-mode` in a Task chat and on the start page once Task is pressed; Galamay
reads the mode from it. A line above the reply sums up the work and is not part of
what Galamay reads. **Gemini can ask a question of its own there:**
`remy-elicitation-card` takes the place of the message box, and the reply gets its
buttons only after the answer. The chat is `needs_user` then, the side panel says
that Gemini is asking, and Galamay presses nothing in the card. Stop asks "Cancel response generation?" first
(`response-generation-cancel-dialog`); after the user's Stop in Galamay, Galamay presses
its "Yes, cancel" (`stopConfirm`) and nothing else there. How Gemini asks for a
permission in this design was not seen. A guest who presses Task gets a page that
offers to sign in. The design below stays supported in case the site still shows it.

| Point | Task design | Backed by |
| --- | --- | --- |
| Pages and chat id | The same as the Chat design | Recorded address of a Task chat |
| Composer | A Lexical editor, `div[data-test-id="prompt-input"][data-lexical-editor="true"]` | Recorded, empty |
| How text goes in | An `insertText` input event, then a paste of at most 4,000 characters, each read back before sending; never the browser's insertion (Lexical loses line breaks with it), as on Kimi | **Unconfirmed**: nothing was typed |
| Send and stop | `form button[aria-label="Send message"]` or a submit button in the form; `form button[aria-label="Stop response"]` | **Unconfirmed**: guessed from the Chat design's labels; no saved page held either (the composer was empty and the form held only a Dictate button) |
| Message list | `[data-chat-scrollport]`, also on an empty start page; it does not hold the composer | Recorded |
| Messages | `section[data-test-id="user-query"]` and `section[data-test-id="model-response"]` | Recorded: nine user turns and ten replies |
| Message ids | None used (the 16-hex id on a turn's wrapper belongs to the user turn and its reply together) | Recorded; Galamay tells a row drawn again from a new one by its words |
| User text | One `p` per line inside `div[dir] > div:first-child`; a blank line is a `p` holding a space; not drawn as markdown (no code, emphasis or list in nine messages), so the text is read by lines and compared by white space | Recorded; **unconfirmed** for a fenced block in a sent message |
| A long user message | An "Expand" button in the second child of `div[dir]` (`userText.cut`); whether the page then holds all the text is unknown | Recorded button; **unconfirmed** behaviour |
| End of a reply | `data-turn-status="settled"` on the reply, then the text must stay quiet for 1 s | Recorded on all ten replies; **unconfirmed**: its value while a reply is written |
| What of a reply is read | The whole turn minus the thinking block (its toggle and the hidden panel, id ending "-content"), the feedback toolbar, the status line and the permission card | Recorded structure; the reading checked on the saved chat (no icon word left; two replies contain code identifiers as inline code) |
| Code blocks | A plain `pre > code`, no language, no trailing line break; a request is folded from a `pre` | **Unconfirmed**: the only `pre` in the saved replies was inside a permission card |
| New chat | `a[data-test-id="new-chat-button"]` | Recorded |
| Signed out, limit, bot check | Not mapped | **Unconfirmed** |
| Older turns of a long chat | Never taken as new messages | **Unconfirmed** |

**The site's own permission card.** A reply can hold
`[data-test-id="confirmation-action-card"]`, with an "Allow" button
(`confirmation-primary-button-0`) and a "Don't allow" button
(`confirmation-secondary-button-0`). **Galamay never presses either, or
anything else inside the card**: every press goes through one place that
refuses it, and a unit test fails if any path clicks in the card. While a
decision button of a card is enabled the chat is `needs_user`, nothing is
sent into it, and the side panel says "Gemini is asking to allow something.
Answer it in the chat." An answered card stays in the page with both buttons
disabled (recorded: two answered cards and one waiting), so it no longer
counts. The card's text is left out of the reply Galamay reads.

**The mode.** The page reports which mode a chat is in (`chat` or `task`:
the design picked, and on the start page the button of the switch that reads
pressed). It goes to the app as `chat_page` `mode` (protocol section 3) and is
shown on Home and on the Sites screen beside the site's name as "Chat" or
"Task". A site without two modes sends none. The page looks every 2 s, and
sends only a change.

**Switching it on request.** The control tool `galamay_chat_mode`, or the
`mode` option of `galamay_chat_send` (protocol section 10), makes the engine
send `set_page_mode`. The page presses the site's mode switch
(`adapter.setMode`) and waits for it to read pressed, then reports
`page_mode_result` with the mode it reads. It presses nothing but that switch:
the press goes through the same single place as every press, which refuses
anything inside the site's permission card (`neverPress`), so Gemini's Allow
button is never pressed. In an empty new chat it works as before. In a chat
that has messages it is done only when the request carries `any_chat`, which
the engine writes only while the user's setting "Let agents switch Gemini
between Chat and Task" is on (on by default), the chat is ready and nothing
is being typed or awaited, and the switch is on the page; otherwise the page
answers in a sentence and presses nothing. A switch that is not found, a chat
that is not ready, or a mode that does not read pressed after the press is
reported as a failure in words. It is a change of the site's page and no
permission of Galamay's. Which composer the page shows right after Task is
pressed on the Chat design's start page is **unconfirmed**, the Task start
page that was saved has no switch, so pressing Chat again from there may not
be possible, and the press in a chat that has messages was tried only on
hand-made pages, not live.

On a design that is neither (a Lexical editor that is not the Task
composer) Galamay does not find its composer, does nothing, and names the
page as a design it does not support; that selector is **unconfirmed**.

## ChatGPT

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/c/<id>`; elsewhere (`/gpts`, `/library`, `/images`, `/codex`, settings) Galamay reads nothing | Recorded routes |
| GPT and project chats | `/g/<name>/c/<id>` is left off: Galamay does nothing there | **Unconfirmed**: such chats were not opened |
| Chat id | After the first send the address is `/c/local-chatgpt%3A<id>` (a temporary id, not used) for about half a second, then `/c/<uuid>` | Recorded, twice |
| Composer | The ProseMirror editor, `form[data-chatgpt-composer] div.ProseMirror[contenteditable="true"][role="textbox"]`. Its label follows the page's language and is not used. There is no `#prompt-textarea` and no textarea | Recorded (round 3) |
| How text goes in | The browser's text insertion only | Recorded: exact with 12,000 characters. A paste of that length becomes an attachment, and an `insertText` input event does nothing, so neither is used |
| Send | Enter sends. The send button (`type="submit"` in the form) exists only while the composer holds text | Recorded |
| Stop | `button[aria-label="Stop"]` in the form | Recorded in English; **unconfirmed** in other languages |
| Page shown (2026-12-15) | The site keeps the page left behind alive: after a chat was opened and New chat pressed, two `div[data-app-shell-active-page]` (`"true"` shown, `"false"` kept, with `display: none` wrappers) sit beside the sidebar, each with its own `main`, `form[data-chatgpt-composer]` and the old messages, the kept one first in the document. Galamay looks only inside the one marked `"true"` (`root`), looked up again each time, so it types into and reads back the message box that is shown. The New chat button is also looked for outside it, in the sidebar | Seen live and in a saved page (2026-12-15): the probe found 2 message boxes, and a send ended as `not_inserted` |
| Message list | `[data-virtualized-turn]`, one per exchange; none exists before the first message | Recorded |
| User text | `[data-user-message-bubble] div[dir="auto"]` | Recorded |
| User text drawn as markdown (2026-12-15) | A fenced code block in a sent message becomes `pre > code[data-language]` inside the text element, so the fence lines and the language are not in its text. Other lines stay plain text with line breaks (`- ` list lines stay literal text); a message with real markdown saved earlier is drawn as `p`, `h3`, `ul` and `strong`. Galamay reads the text as it reads a reply (a fence with its language) and compares a sent message by its letters (`ownTextMatch: 'letters'`) | Seen live and in a saved page (2026-12-15); a fence without a language was not seen (**unconfirmed**) |
| Long messages cut (2026-12-15) | The page keeps only the start of a long user message: its text stops in the middle of a word after about 10,200 characters, and the site's own "Show more" button follows the text wrapper inside the message (`button[aria-expanded="false"][data-markdown-copy="exclude"]`, found by no word of the page's language). While it is there, the start of the page's text counts as Galamay's own text when it is at least 2,000 characters long and the start of what was sent. The first message, with the instruction block, is cut this way, so the block's end and the user's words are not in the page: the chip stands for the block, and the user's words after it come from the text Galamay sent from this page (after a page load, the chip stands alone). Galamay never clicks the button | Seen live and in a saved page (2026-12-15). A saved older page shows the same button on a 2,835-character message, and none on its four short ones; whether that text was cut or only hidden by the site's layout is **unconfirmed** |
| Replies | `[data-chatgpt-assistant-response]`, text in `[data-dil-response]` while streaming and when done | Recorded |
| End of a reply | `[data-response-body]` appears in one change with the final-response flag and Stop going, 1.1 to 1.35 s after the text is complete | Recorded timings (P2, P3) |
| Code blocks | Two renderers. Plain: `code[data-language]` in `[data-code-block-source]`, no `pre`. Highlighted: the exact code in the `data-chatgpt-copy-code` attribute, the language only as a display label. `plaintext` is written as an untagged fence | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | Literal line breaks inside one paragraph | Recorded (P3) |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Turns out of view | Unmounted by the page; Galamay follows the newest turn and never counts turns by what is drawn | Recorded |
| Signed out, bot check, message limit | Not mapped | **Unconfirmed**: not seen |
| A chat too long, "Context window full" (2026-12-15), "Chat memory full" (2026-12-25) | The site puts a notice above the message box (`aside[role="status"]`, with "New chat" and an upgrade button) and takes no more messages in that chat. Galamay tells it by the heading's words (`states.messageCapText`; English wording only, unconfirmed in other languages), reports `message_cap` and presses nothing in it. Not seen live with the rule loaded. |
| Two versions of a reply and "Which option do you prefer?" (2026-12-15) | Now and then the site writes two versions of a reply and asks which is better. The last turn holds `div[data-paragen-layer="true"]` with the card (`[data-paragen-exit-chrome]`: a heading, the tabs Option 1 and Option 2 as `div[role="radiogroup"]`, the buttons "I prefer this option" and "Skip") and both versions, each in a `div[role="region"]` holding a `[data-chatgpt-assistant-response]`; the one not shown is `inert`, `aria-hidden="true"` and `invisible`. While the card is shown the chat is `needs_user` (`states.needsUser`, with the page note that the site is asking). By default Galamay presses "Skip" by itself (`skipCard`): the one enabled `button[type="button"]` in the card whose own trimmed text is `skip` (any case), once per card, 1.5 s after the card is shown (a hidden tab waits until it is shown). It presses nothing else in the card: `neverPress` still bars the tabs and "I prefer this option" (the trace says `site_card skip pressed`, or `site_card skip none` when no single such button is found). The user's switch "Skip a site's 'which reply is better' question" in the side panel turns this off (on by default); off, or with the card still there 5 s after the press, the user answers it. While a Skip is still to come, and up to 5 s after it, a finished reply is held (`reply_held why=site_card`), as the site may keep the other version; the version not shown is never read, counted or reported as the reply (`assistantIgnoreWithin`: `[inert], [aria-hidden="true"]`). English wording only: in another language no button matches and the user answers. Which version the site keeps after Skip is **not known** | Seen live and in a saved page (2026-12-15); the press and the hold are tested with a page of the same shape; **unconfirmed live** with Galamay |
| The words of an earlier reply shown for a moment (2026-12-15) | Seen live: after Galamay sent a tool result, the page showed for about a second the words of an earlier reply (the one holding the call) in the place of the new reply, with its end marker there and the stop button gone. Galamay reported it at once (`waited=0`), so the same call ran again and its same result was sent, six times, until the page drew the real reply. Rule: a finished reply whose words are the same as the last reply reported in this chat, for another turn, is held for 2.5 s (`SAME_REPLY_WAIT_MS`; trace `reply_held why=same_as_last`) and read again; if its words change it goes by the usual rule (the same words for 1.2 s); after the 2.5 s it is reported whatever it says, since an AI may truly repeat itself (so such a repeat comes 2.5 s late). Held per chat. What on the page does this is **not understood**: only the defence is known to work, in tests with a page of the same shape | Seen live; the hold is tested; **unconfirmed live** |

Known limits:

- Replies can be shaped by the account's custom instructions; a request to
  reply with an exact text is not always followed.
- Text pasted by the user that the site turns into an attachment is not
  recognised as an attachment by Galamay (its selector was not recorded).

## Grok

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/c/<id>`; elsewhere (`/imagine`, `/project/...`, `/bots`, `/library`, settings) Galamay reads nothing | Recorded routes |
| Project chats | Left off: Galamay does nothing in them | Their address is **unknown**: the sidebar shows projects and chats as buttons without an address |
| Chat id | `/c/<uuid>` about half a second after the first send; `?rid=<reply id>` is added and changes with each reply, and is never part of the chat id | Recorded |
| Composer | The Tiptap editor, `form[data-composer] div[data-query-bar-editor][contenteditable="true"]` | Recorded |
| How text goes in | The browser's text insertion, then a paste of at most 12,000 characters | Recorded: both exact with 12,000 characters, no attachment; an `insertText` input event does nothing |
| Send and stop | Enter sends. `button[data-testid="chat-submit"]` while the composer holds text; `button[data-testid="composer-stop"]` while the reply is written | Recorded |
| Message list | `[data-testid="chat-transcript-scroller"]`; before the first message there is neither it nor a `main` element | Recorded |
| Messages | Rows `div#response-<uuid>`; the user's row has `data-user-message-row`, its text in `[data-bubble-text]`; the reply's text is `[data-response-markdown]` | Recorded |
| User text drawn as markdown (2026-12-15) | The text element is drawn as markdown, as on ChatGPT: paragraphs as `p`, lists as `ul > li` (the markers are gone), and a fenced code block as a code card `div[data-markdown-code]` with a `bdi` label (the language), a "Copy code" button and `pre > code`, so the fence lines are not in the text and the label is. Galamay reads the text as it reads a reply (the card back as a fence with its language, `userText.markdown`), leaving out buttons and `[data-pdf-exclude]` parts, and compares a sent message by its letters (`ownTextMatch: 'letters'`). Before this the first message, long and with the instruction block, never matched what Galamay had sent: a new chat's id was judged another conversation after 4 s and the reply was lost. The message is not cut (the saved page's text ends with the end of the block and the user's words) | Seen live and in a saved page of that chat (2026-12-15); read back with a test page of the same shape |
| End of a reply | The footer actions appear when Stop goes, while the text grows for up to 0.4 s more, so the reply ends when the footer is there, Stop is gone, and the text has not changed for 1 s | Recorded timings (P1 to P3) |
| Code blocks | `[data-markdown-code]`, code `pre > code`. The language is only a display label: "Galamay", "JSON", "Text" (none); written as `galamay`, `json` and an untagged fence | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | `<br>` inside a paragraph | Recorded (P3) |
| Usage limit | `[data-testid="usage-limit-notice"]` in place of a reply: reported as the message limit, never clicked | Recorded (first round) |
| Status chip | Set 56 px from the top of the window (`chipTop`), because at the top centre it sat on the chat's title in the page header | Seen live (2026-12-15) |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Signed out, bot check | Not mapped | **Unconfirmed**: not seen |

## claude.ai

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/new` and `/chat/<id>`; elsewhere (`/project/...`, `/projects`, `/recents`, settings) Galamay reads nothing | Recorded routes |
| Project chats | Said to use `/chat/<id>` too, which Galamay treats as any chat | **Unconfirmed** |
| Chat id | `/chat/<uuid>` about 20 ms after the send, before the reply starts | Recorded |
| Composer | The Tiptap editor `div[data-testid="chat-input"]` | Recorded |
| How text goes in | The browser's text insertion, then an `insertText` input event, then a paste of at most 4,000 characters | Recorded: the first two exact with 12,000 characters. A paste stays text up to 4,095 characters and becomes an attachment (`[data-testid="file-thumbnail"]`) from 4,096 |
| Removing such an attachment | The thumbnail's remove button | **Unconfirmed**: where that button sits relative to the thumbnail |
| Send and stop | Enter sends. `button[data-testid="chat-input-send"]`, replaced by `button[data-testid="chat-input-stop"]` while the reply is written | Recorded |
| Message list | `[data-testid="transcript-list"]` or the turns `article[data-transcript-row]`; a new chat has neither, only the pane scroller | Recorded |
| Replies | `[data-testid="assistant-message"]`, text in `[data-reply-words]`; a hidden heading and a status row in the same node are left out | Recorded (round 3) |
| End of a reply | The final text comes in the same change that sets `data-is-streaming="false"`; Stop goes 5 to 7 ms later | Recorded timings (P1 to P4) |
| Code blocks | `language-<tag>` on `code`; an untagged block has no label | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | `<br>` inside a paragraph | Recorded (P3) |
| User text drawn as markdown (2026-12-15) | The user's own text is drawn as markdown: in `[data-testid="user-message"]` the lines are `span > div > p[dir=ltr]` (one `p` per paragraph, `br` for the line breaks inside it), a list is `ul > li` with the markers gone, and a fenced block is a plain `div > div > pre > code` with **no** language, no label and no group role. Galamay reads the text as it reads a reply (`userText.markdown`, buttons and `[data-chrome]` left out) and compares a sent message by its letters (`ownTextMatch: 'letters'`) with the fence's language tag left out of the letters on both sides, since this site drops it. Before this the first message, with the instruction block, matched only by the tolerant rule (`user_claimed how=say match=alike`); results messages matched exactly. A saved page of such a chat read with the adapter: a results message has the key of the text sent (the notice and the result block; the time line and the tool output are taken from the page); the first message holds every fixed line of the block in order, and the places where it differs from a block built from the repo alone are the tool list, the example call, the folders and the section "Tools of servers the user connected", which the engine adds after the tool list | Seen live and in a saved page (2026-12-15); read back with a test page of the same shape; the first message's full key was not compared with a text built by the engine |
| Page names that are no chat title (2026-12-15) | "New chat" (a new chat was told as titled so); no title is told while the address has no chat id | Seen live |
| Usage banner | "You've used N% of your weekly limit" above the composer does not block it and is not a message limit | Recorded at up to 63%; what the page shows at 100% is **unconfirmed** |
| Lists and inline code | Read as markdown lists and backticks (`code` without a `language-` class) | **Unconfirmed**: not produced |
| Signed out, bot check | Not mapped | **Unconfirmed**: not seen |
| Message limit (2026-12-15, from a saved page) | The site marks the row above the message box (`[data-composer-send-blocked]`) and puts up a dialog (`[data-perf-overlay="message_limit_modal"]`). Either gives `message_cap`. Galamay presses nothing in them (`neverPress`). Not seen live with Galamay loaded. |

Known limits:

- Text left in the composer comes back after a reload; Galamay then refuses
  to type into it until it is empty, as on every site.
- Long chats are likely drawn only in part (the page sizes rows for that);
  this was not seen with four turns.

## DeepSeek

Observed by hand on 2026-12-09 in one new chat with six messages, on the
free default model. What was seen live is marked below.

**Terms and data.** Read DeepSeek's terms of use and privacy policy before
using Galamay there. Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI
asked for) goes to DeepSeek like any message you write. Where this site stores
and processes what you send, and whether it may be read by people or used
to train models, was not checked for this document (2026-12-09); read its
privacy policy.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/a/chat/s/<uuid>`; elsewhere Galamay reads nothing | Recorded routes; other pages **unconfirmed**: not visited |
| Chat id | `/a/chat/s/<uuid>` 30 to 150 ms after the first send, straight from `/`, with no temporary id | Recorded |
| Page name that is no chat title (2026-12-15) | The page's own name "DeepSeek - Into the Unknown" was told as a chat's title, also once the chat had its id (`noTitle`) | Seen live |
| Tab in the background (2026-12-15) | The site did not draw a sent user message for 26 minutes in a hidden tab, until the tab was looked at | Seen live |
| A reply reported before its code was drawn (2026-12-15) | The reply's code box was reported empty (the app read a `galamay` block with no code) although the stop control had gone and the action bar was there; a saved page of the same chat shows every reply complete, so the box was drawn first and filled later. Galamay now holds a reply back while a code box of it has no code, and while its text changed within the last settle time (`REPLY_SETTLE_MS`, 1.2 s; for this site `settleMs` is 1.2 s too), for at most 20 s (`EMPTY_BLOCK_WAIT_MS`), then reports it as it is. The marker "Read aloud" is looked for only inside the reply followed (it has no `replyDoneScope`), so one of an earlier reply never counts for it | Seen live; the hold is tested with a page of the same shape; **unconfirmed live** |
| A first message the site took and drew late (2026-12-15) | The site opened the new chat (the address got its id) and emptied the message box at once, and drew the user's row 22 s later. A send is answered `not_sent` only when the composer is empty and neither the address got an id nor the stop control showed; otherwise it waits for the row, up to 28 s from the start of the send (`SEND_TAKEN_WAIT_MS`: the app counts a send as unanswered after 30 s), and the row is then taken as the message sent. The "no message list" and "no message box" checks do not report an error during that wait | Seen live; tested with a page of the same shape; **unconfirmed live** |
| Composer | The textarea `textarea[name="search"]`; its value set through the element's setter plus an `input` event | Recorded: exact with 5 lines and with 12,000 characters, no attachment |
| No paste | A paste of more than 2,000 characters becomes a file chip, so Galamay never pastes | Recorded |
| Longest message | 40,000 characters. A results message that is longer is refused before anything is typed, and the app is told why in plain words | The cap was reported for free input; the recording typed 12,000 characters without reaching one. **Unconfirmed** exactly |
| Send and stop | Enter sends. One round control with no label: Send while text waits in the composer; while the reply is awaited it is disabled with a spinner, and while it is written it is enabled with the composer empty. Galamay reads it as stop only with the composer empty or the spinner shown | Recorded classes and states |
| Stop clicked | Galamay's Stop and the user's click on the control while a reply is written | **Unconfirmed**: the click itself was not tried. A user who types into the composer while a reply is written and then clicks the control may be taken as sending |
| Message list | A virtualised list: only the turns on screen are in the page, older turns leave it. Each turn is an item with `data-virtual-list-item-key` | Recorded |
| Rows that leave and come back | The key of a user row is only compared (`rowKey`; user keys negative, counting down by 2, replies positive, counting up by 2, as two pages show). A new message is a row whose element, key and words are unseen, never one judged by how many rows the page holds; rows drawn again on scrolling are history | Seen live on 2026-12-15 (a send after three older rows had left was not seen); the fix is checked by unit tests only |
| Outline on the right | A second, narrow list repeats every user message without that attribute; it is never read | Recorded |
| Messages | The user's text is `.ds-collapsible-text > div > span`, one text with its line breaks, not drawn as markdown; the reply is `.ds-markdown` | Recorded (a 40-line message read back exactly) |
| End of a reply | The action bar (with "Read aloud") comes in the same change in which the control goes back to disabled Send; the text does not change after that. The reply ends when the bar is there and the text has been quiet for 0.3 s | Recorded timings (P2 to P4) |
| Code blocks | `.md-code-block`; the code is the text of `pre` (there is no `code` element). The language is only the banner text, beside Copy and Download, which are left out; "text" means none | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks, lists, inline code | `<br>` inside a paragraph; list markers drawn by CSS; inline code in `code` | Recorded |
| Web search | The page's Search switch (labelled "Search" or "Smart Search", depending on the load) is on after every page load and stays off within the page once switched off. While it is on, the side panel says the AI may mix web content into its replies. Galamay never clicks it | Recorded: on after each of two reloads |
| DeepThink | Output of the thinking mode is not read specially | **Unconfirmed**: stayed off in every message |
| Message limit, "Messages too frequent" (2026-12-15) | Sent too fast, the site refuses the message and writes "Messages too frequent. Try again later." in a `span` under the bubble of that message, inside its row. Galamay tells it by the words (`states.messageCapText`, `selector: 'span'`, `pattern: '^messages too frequent'`, `inRow: true`) and reports the message limit. The same words inside the user's text (`.ds-collapsible-text > div > span`) or a reply (`.ds-markdown`) are not the notice, and a notice in an older row, with a message after it, does not hold the state (see "A notice in the row of a message" below). English wording only, unconfirmed in other languages | Seen live; unit tests on made-up pages of that shape |
| Signed out, bot check, other limits | Not mapped | **Unconfirmed**: none seen |

Known limits:

- Web search: Galamay warns but does not block. A reply with web content in
  it is passed to the app like any other; only a `galamay` block in it is
  ever acted on, and every change still follows the approval rules.
- The turn keys are list positions, not message ids, so a turn is found
  again by its place and text. Scrolling up draws older turns again; they
  are never taken as new messages, because only a message sent from the
  page a moment ago is.

## Mistral Le Chat

Observed by hand on 2026-12-09 on a free account, in one new chat with four
messages, and once more on the new-chat page. The site had just been
renamed and reworked (it calls itself "Vibe", with "Work" and "Code"), so
it may change again soon. What was seen live is marked below.

**Terms and data.** Read Mistral's terms of use and privacy policy before
using Galamay there. Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI
asked for) goes to Mistral like any message you write. Where this site stores
and processes what you send, and whether it may be read by people or used
to train models, was not checked for this document (2026-12-09); read its
privacy policy.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/work` (a new chat) and `/work/<uuid>`; `/chat` redirects to `/work`. Elsewhere (`/knowledge`, `/code`) Galamay reads nothing | Recorded routes |
| Page name that is no chat title (2026-12-15) | "Vibe Work" (a new chat's page name) was told as the title (`noTitle`) | Seen live |
| Tab in the background (2026-12-15) | Went `busy` then `needs_user` exactly 90 s after a send in a hidden tab, and went on when the tab was shown | Seen live |
| Message limit (2026-12-15) | A notice above the composer: a line "You've used your messages for now", a second line, and an upgrade button, with no stable attribute. Galamay tells it by the words of the first line in a `p` that is not inside a message of the chat (`states.messageCapText`, English only), and reports the message limit, even while a stop control is shown. A saved page of the limit shows no stop control (the live chat showed one and went `busy`, then `needs_user` after 96 s, **not reproduced**), and its only submit button with an icon ("Cannot send empty message") is disabled, so neither the send nor the stop selector reads that page as busy | Seen live; the notice's shape seen in a saved page; the other languages **unconfirmed** |
| Older chat links | `/chat/<uuid>` is left off: Galamay does nothing there | **Unconfirmed**: such links were not opened |
| Chat id | `/work/<uuid>` about 0.7 s after the first send, without a page load | Recorded |
| Composer | The ProseMirror editor, `[data-composer-editor] .ProseMirror[contenteditable="true"]`. Sent messages are drawn with ProseMirror too (read-only), so the composer is only ever found inside that wrapper | Recorded |
| How text goes in | The browser's text insertion, then a paste of at most 500 characters | Recorded: insertion exact with 12,000 characters, no pill; a paste of 1,000 characters or more becomes a pasted-text pill (an attachment), 500 stayed text; an `insertText` input event does nothing |
| Send and stop | Enter sends. The last submit button of the form (an empty one sits before the editor), disabled while the composer is empty; "Stop generation" while the reply is written | Recorded |
| Message list | Turns `[data-message-author-role="user"]` and `"assistant"`, none before the first message | Recorded (round 3) |
| Message ids | `data-message-id`; a new reply's id starts with "assistant" for about a second and is not used | Recorded |
| User text | One `p` per line in the read-only editor of the turn | Recorded |
| Reasoning | A collapsed "Thought for 1s" section before some replies; only the answer part (`[data-message-part-type="answer"]`) is read | Recorded (P1, P2; absent in P3, P4) |
| End of a reply | No marker of its own: the reply ends when Stop is gone and the answer has not changed for 1 s. The last words can land just as Stop goes. A "Was this helpful?" strip comes and goes for about 1.5 s after, outside the answer | Recorded timings (P1 to P4) |
| Code blocks | `[data-testid="code-block"]`, code `pre > code` (one line element per line); the tag is in its header, "text" for none | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | `<br>` inside a paragraph | Recorded (P3) |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Knowledge banner | "Knowledge automatically saves key insights from your chats" above the composer: not a state, never clicked | Recorded |
| Instruction block drawn in a sent message | Its code fence as the read-only editor draws it | **Unconfirmed**: no message with a code fence was sent |
| Stop label | "Stop generation" in English; in another language Galamay would not see the reply being written | **Unconfirmed** for other languages |
| Signed out, bot check, limits | Not mapped | **Unconfirmed**: none seen |

Known limits:

- No long chat was tried: all eight turns of the recorded chat stayed in the
  page.

## Kimi

Observed by hand on 2026-12-09 on www.kimi.ai with a free account, in one
new chat with four messages, and once more on the new-chat page. What was seen live is marked below. Only `www.kimi.ai` is supported:
`www.kimi.com` runs the same app with a session of its own and was seen
only signed out, and the regional hosts are left out.

**Terms and data.** Read Kimi's terms of use and privacy policy before
using Galamay there. Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI
asked for) goes to Kimi like any message you write. Where this site stores
and processes what you send, and whether it may be read by people or used
to train models, was not checked for this document (2026-12-09); read its
privacy policy.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/chat/<id>`; elsewhere Galamay reads nothing | Recorded routes; other pages **unconfirmed**: not visited |
| Page name that is no chat title (2026-12-15) | A long marketing line that starts "Kimi AI Official Site" was told as the title; the rest of the line changes, so it is matched from its start (`noTitlePattern`). On 2026-12-22 it started "Kimi AI with" and a model's name | Seen live |
| Start page seen as not a chat page (2026-12-15) | Seen live: on the start page where a new chat is typed the page reported `path=off` (no chat page of the site) and the state `error`, with the message box found. The spec accepts `/` and `/chat/<anything>`; the saved page's New chat link points to `/?chat_enter_method=new_chat`, which is `/` and accepted. The start page's address that was not accepted is **not known** and nothing was added for it: it is to be asked for (path only, no ids) | Seen live; address **unconfirmed** |
| Chat id | First a pending `/chat/pa...` id (not hex, so not taken as an id), then the real one about 2 s later, with `?chat_enter_method=...`, which is not part of the id | Recorded |
| Composer | The Lexical editor, `.chat-input .chat-input-editor[contenteditable="true"][data-lexical-editor="true"]` | Recorded |
| How text goes in | An `insertText` input event, then a paste of at most 4,000 bytes. The browser's text insertion is never used: it loses the line breaks | Recorded: the input event and a paste keep line breaks; a paste over 4,000 bytes becomes a TXT attachment and leaves the editor empty. The input event was not tried with 12,000 characters: if it does not take a long text, nothing is sent and the app is told `not_inserted` (**unconfirmed** for long texts) |
| Send and stop | Enter sends. One element, `.send-button-container`; its class gives the state: `disabled`, none (ready), `loading` (just sent), `stop` (writing), then `disabled` | Recorded |
| Message list | `.chat-detail-main`, only on a chat page; turns `.segment-user` and `.segment-assistant`, with no message ids | Recorded (round 3) |
| User text | `.user-content__text`, one text with its line breaks | Recorded |
| Thinking | A collapsed "Thinking process" before each reply, whose text is not in the page; only the answer markdown is read | Recorded |
| End of a reply | No marker of its own: the reply ends when the control leaves `stop` and the text has not changed for 0.5 s. The final text was there about 0.5 s before, in every reply | Recorded timings (P1 to P4) |
| Code blocks | `.segment-code`, code `pre > code`; the tag is the `language-<tag>` class (`language-plain` for none). The label shows known languages in capitals ("JSON") and is not used | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks in a paragraph | 120 lines in one `div.paragraph` | **Unconfirmed**: how the breaks are drawn inside it was not recorded |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Onboarding card | "Hi, I'm Kimi ... Try it": not a state, never clicked | Recorded |
| Stop clicked | Galamay's Stop clicks the control while it reads `stop` | **Unconfirmed**: not tried |
| Site crowded dialog (2026-12-15) | A dialog of the site's own, "Too many people are chatting", with "Got it" and "Upgrade", in `.modal-mask`. Shown, the chat is `needs_user` (`states.needsUser`: `.modal-mask [data-testid="confirm-dialog"]`), and Galamay presses nothing inside `.modal-mask` (`neverPress`; the trace says `press refused why=never_press`). English wording is not used to find it. Gone, the chat is ready again | Seen live; unit tests on made-up pages of that shape |
| Signed out, bot check, other limits | Not mapped. On www.kimi.com a signed-out send opens a sign-in dialog | **Unconfirmed** on www.kimi.ai |

## OpenRouter

Observed by hand on 2026-12-09 at `openrouter.ai/chat` with a signed-in
account: first the composer alone, then one room with a free model ("Muse
Ember 1.1 (free)") and four messages, and the new-room page. What was seen live is marked below.

**Cost.** OpenRouter charges per token against the account's credits. Each
message Galamay types (the instructions, and results with file content in
them) is billed like any message you write, at the price of the model the
room uses. With the free model, each reply's cost line read "$0". Pick a
free model if you do not want Galamay's messages to cost anything.

**Terms and data.** Read OpenRouter's terms of use and privacy policy before
using Galamay there. Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI
asked for) goes to OpenRouter, and from there to the provider of the model the room uses, like any message you write. Where this site stores
and processes what you send, and whether it may be read by people or used
to train models, was not checked for this document (2026-12-09); read its
privacy policy.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/chat`; elsewhere Galamay reads nothing | Recorded routes; other pages **unconfirmed**: not visited |
| Page name that is no chat title (2026-12-15) | "AI Chat Playground - Compare AI Models Side by Side" was told as the title (`noTitle`) | Seen live |
| Tab in the background (2026-12-15) | Went `busy` then `needs_user` exactly 90 s after a send in a hidden tab | Seen live |
| An empty room that has its id (2026-12-15) | The site now gives a new room its id before any message. Such a room has no `message-list-content`; the block of preset cards (`[data-testid="playground-model-presets"]`, `emptyChat`) stands in its place. While it is shown and no message of Galamay's waits to be drawn, a missing message list is no problem (before, the page was reported as `error`, "messages" held), and a reply restored from before a reload is let go after 1.5 s (trace `reply_dropped ... why=empty_chat`) instead of leaving the chat `busy`. A restored reply is not let go on "no messages" alone: a page still loading shows none | Seen live and in a saved page of an empty room |
| Chat id | The room, in the query: on the first send the address becomes `/chat?room=orc-<digits>-<letters and digits>`, about 0.7 s after Enter | Recorded |
| Composer | `textarea[data-testid="composer-input"]`; Galamay sets its value | Recorded: setting the value works, 12,000 characters included; a paste of 12,000 characters becomes a file attachment, so a paste is never used |
| Send and stop | Enter sends. One button, `data-testid="send-button"`, labelled "Send message" or "Stop" | Recorded |
| Message list | `[data-testid="message-list-content"]`, only once there is a message; turns `user-message` and `assistant-message` | Recorded (round 3) |
| User text | The bubble's collapse region; the page puts a line break character after each `<br>` | Recorded (P4) |
| Reply | `[data-message-bubble="assistant"]`; the model name above it and the cost line below it are not read | Recorded |
| End of a reply | The cost line (`generation-cost-line`) is there, the button reads "Send message", and the text has not changed for 0.6 s: the page still types out the end for 100 to 400 ms after the cost line comes | Recorded timings (P1 to P3) |
| Code blocks | `[class~="group/codeblock"]`, code `pre > code` with one line break at its end removed; the tag is the header's text; a block without a tag has no header | Recorded and checked byte for byte (P1, P2, P4); the code ended with a line break in P1 and P2, not in P4 |
| Line breaks in a paragraph | 120 lines in one `p`, drawn as `<br>` | Recorded (P3); whether a line break character follows each `<br>` in a reply was not recorded, and both read the same |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Stop clicked | Galamay's Stop clicks the button while it reads "Stop" | **Unconfirmed**: not tried |
| Message limit, "Rate limit exceeded" (2026-12-15) | A free model's provider refuses a message sent too soon, and the site writes "Rate limit exceeded" in the reply's row (`[data-testid="assistant-message"]`), outside the reply's bubble (`[data-message-bubble="assistant"]`); the reply never finishes. Galamay tells it by the words (`states.messageCapText`, `selector: 'div[data-dd-privacy="hidden"] span'`, `pattern: 'rate limit exceeded'`, `inRow: true`) and reports the message limit. The same words inside the user's text or a reply's bubble are not the notice, and a notice in an older row, with a message after it, does not hold the state (see "A notice in the row of a message" below). English wording only, unconfirmed in other languages | Seen live; unit tests on made-up pages of that shape |
| Signed out, other limits, credits | Not mapped. An "Insufficient credits" dialog is in the page and never opened | **Unconfirmed** |

## T3 Chat

Observed by hand on 2026-12-09 at `t3.chat` with a free account, in one new
chat with four messages, and once more on the new-chat page. What was seen live is marked below.

**Model replies.** With the default model, two of the four test replies
were partly refusals: one wrapped the requested code block in a warning
about "a JSON payload targeting a local filesystem listing", and one
declined to write 120 numbers. That is the model's behaviour, not the
page's, but Galamay's requests may meet the same on this model.

**Terms and data.** Read T3 Chat's terms of use and privacy policy before
using Galamay there. Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI
asked for) goes to T3 Chat, and from there to the provider of the model you picked, like any message you write. Where this site stores
and processes what you send, and whether it may be read by people or used
to train models, was not checked for this document (2026-12-09); read its
privacy policy.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/chat/<id>`; elsewhere Galamay reads nothing | Recorded routes; other pages **unconfirmed**: not visited |
| Tab in the background (2026-12-15) | Went `busy` then `needs_user` exactly 90 s after a send in a hidden tab | Seen live |
| A reply reported before its code was drawn (2026-12-15) | Seen live: 1.8 s after the reply was first seen and 1 s after Cancel went, an empty `galamay` block was reported (the reply before it was fine). The site has no done marker, so the hold works on the stop control alone: a reply with a code box that holds no code, or whose text changed within 1.2 s, waits (at most 20 s). Whether the box exists with its code drawn by a later step of the highlighter was not seen in the saved page (it shows only finished boxes: `div.shiki > pre.shiki > code` with a `span.line` per line) | Seen live; the hold is tested with a page of the same shape; **unconfirmed live** |
| Chat id | The page makes it and puts `/chat/<uuid>` in the address about 40 ms after the send | Recorded |
| Composer | `#chat-input-form textarea#chat-input`; Galamay sets its value | Recorded: setting the value works, 12,000 characters included; a paste of 12,000 characters becomes an attachment, so a paste is never used |
| Send and stop | Enter sends. The submit button reads "Send message" with text; while a reply is written "Cancel message" takes its place (it reads "Loading conversation..." for the first 250 ms or so) | Recorded |
| Message list | `#chat-scroll-container div[role="log"]`, there before the first message with a welcome block in it; only rows with `data-message-id` are messages. 2026-12-15: seen in a saved page, the log sits one level deeper | Recorded (round 3); the deeper place seen in a saved page |
| User text | The message's `.prose`; line breaks are `<br>` with no line break character. 2026-12-15, seen in a saved page: the user's own text is drawn as markdown: one `p` per paragraph, a code box drawn as the reply's own (label `data-language-id`, buttons, `pre.shiki > code`), and `ul > li` with the markers gone. Galamay reads it as it reads a reply (`userText.markdown`, buttons and hidden text left out) and compares by letters (`ownTextMatch: 'letters'`); before this the first message, with the instruction block, matched only by the tolerant rule (`match=alike`). Read back from the saved page, the first message starts with the block, holds a `galamay` fence, and ends at the user's words; the instruction block ends exactly at the end of one child of `.prose`, so the chip hides it alone. Its full key was not compared with the text the engine sent | Recorded (P4); the markdown drawing seen in a saved page |
| Reply | The `[role="article"][aria-label="Assistant message"]`; hidden headings ("Assistant reply") and buttons are not read. Its row comes only with the first words, about 4 s after the send | Recorded |
| End of a reply | No marker of its own: Cancel is gone and the text has not changed for 0.3 s; a code box with no code holds the report back (see above) | Recorded timings (P1 to P4) |
| Code blocks | Shiki: `pre.shiki > code`, one line element per line and an empty last one, so one line break at the end is removed; the tag is `data-language-id` on the label, "text" for none | Recorded and checked byte for byte (P1, P2, P4) |
| Long replies | 120 lines in one paragraph | **Unconfirmed**: the model declined |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Stop clicked | Galamay's Stop clicks "Cancel message" | **Unconfirmed**: not tried |
| Free plan | Web search and attachments are not available on it | Recorded (the composer's labels) |
| Bot check (2026-12-15) | After many messages in a short time the site puts up a bot check, a frame `iframe[title="hCaptcha challenge"]`. The page keeps one such frame for every message sent, hidden (an ancestor has `aria-hidden="true"` and `visibility: hidden`), so the state `captcha` holds only while one of them is shown (`states.captcha` matches any shown element, not only the first). The check is shown and hidden by the `aria-hidden` attribute of a frame the page already holds, so the spec lists it in `observe`. Galamay presses nothing in it (`neverPress: 'iframe[title*="hCaptcha"]'`): the user answers it | Seen live; unit tests on made-up pages of that shape |
| Signed out, other limits | Not mapped | **Unconfirmed** |
| Brave | Brave's content blocker brings a banner asking to allow the site; the chat worked without that | Recorded; other browsers not tried |

## Z.ai

Recorded on 2026-12-22 at `chat.z.ai`, signed in on a free account (one new
chat) and as a guest. The spec (`apps/extension/src/providers/zai.ts`) is
tested against fixtures rebuilt from that recording. A first task went through
on the site the same day with GLM-5.3-Flash: three calls in one block, an
approval, the results typed back, and a file written byte for byte.

**Terms and data.** Read Z.ai's terms of use and privacy policy before using
Galamay there. Everything Galamay types into the chat (the instructions, and
results with the file names and file content the AI asked for) goes to Z.ai
like any message you write. Where the site stores and processes what you
send, and whether it is used to train models, was not checked for this
document.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/c/<uuid>`, about 0.4 s after the first send; elsewhere Galamay reads nothing | Recorded; other pages **unconfirmed**: not visited |
| Signed out | A guest can chat (a "Sign in" button, name "Guest"), so no state is told for it | Recorded |
| Composer | `textarea#chat-input`; Galamay sets its value and clicks the send button. Enter right after such a value was not taken once | Recorded, line breaks included |
| Send and stop | Send is `button#send-message-button`. While a reply is written its place holds a button without that id, labelled "Stop", and only the English label tells it: how the row of controls is built was not recorded. In another language the page would not be seen as writing (the end of a reply is still seen by its row of actions) | Recorded; other languages **unconfirmed** |
| Rows | Every message has `id="message-<uuid>"`; a user's row has the class `user-message`, a reply's holds `.chat-assistant`. The empty `message-<uuid>-start` inside a row is not one | Recorded |
| User text | `[data-user-bubble="true"]`: one text node, exactly as typed, whole although the box is cut off on screen. In a long message the button "Show full message" follows inside the same element and is left out | Recorded; the button seen live |
| Tab in the background (2026-12-22) | A press of the send button does nothing that can be seen, the text stays in the box, and the message goes out when the tab is shown | Seen live |
| Reply | Every `.chat-markdown` right under `.markdown-prose`: when the AI runs a tool of the site's in the middle ("Ran 1 command"), the reply goes on in a second one after it, seen live. The thinking before it (seen to take 3 to 60 s) is behind a "Thought Process" button and its text is not in the page. Inline code is `code` | Recorded |
| End of a reply | The row gets the actions "Copy" and "Regenerate" at the moment the send button is back | Recorded; the labels in other languages **unconfirmed** |
| Code blocks | `pre.app-code-pre > code` with whole lines; the tag from `data-lang` or the `language-` class, none for a plain box (its label reads "text") | Recorded; checked byte for byte in the fixtures |
| No capacity | The reply row holds a red box ("Model is currently at capacity...") in the place of a reply, has Copy and Regenerate all the same, and a dialog "Currently in peak hours" comes. Galamay never takes such a row for a reply and presses nothing (`neverPress: '[role="dialog"]'`). The box in the last row is told as the site's message limit, by its colour class, so that it does not depend on the language; any other error written in such a box would be told the same way. Choose another model or wait, then send again yourself. Sending again in that chat after a change of model went to `/` with the text still in the box and nothing sent | Recorded, seen twice; `role="dialog"` seen live |
| Page title | "New Chat \| Z.ai - Advanced AI Chatbot ..." for a chat, the part from "Z.ai" on for the start page. Both are no title; for a named chat the same tail is cut off | Recorded for those two; a named chat's title **unconfirmed** |
| Model | The model button's first line (for example "GLM-5.3-Flash"); the effort on its second line is left out | Recorded; how the two lines are built **unconfirmed** |
| Attaching | A file input and an upload button are there | Recorded; attaching **unconfirmed**: not tried |
| Daily quota | The same red box ("Your daily usage quota for this feature has been exhausted") and a dialog "Quota exhausted". While the dialog is open the page behind it is marked `aria-hidden`; the limit is told all the same | Seen live, 2026-12-22 |
| Bot check, questions | Not seen | **Unconfirmed** |

## Perplexity

Recorded on 2026-12-22 at `www.perplexity.ai`, signed in on a free account,
in one new chat. The spec (`apps/extension/src/providers/perplexity.ts`) is
tested against fixtures rebuilt from that recording. A first task went through
on the site the same day: three calls in one block, an approval, the results
typed back, and a file written byte for byte. On 2026-12-23 it read a file of
600 lines in six pages, five of them asked for in one reply, and gave the right
lines back; after four more steps the site's free limit was used up. A recording
of 2026-12-15 showed an older design of the page; only the newer one is read.

**Terms and data.** Read Perplexity's terms of use and privacy policy before
using Galamay there. Everything Galamay types into the chat (the
instructions, and results with the file names and file content the AI asked
for) goes to Perplexity, and from there to the provider of the model that
answers, like any question you write. The site searches the web by default.
Where it stores and processes what you send, and whether it is used to train
models, was not checked for this document.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/session/<uuid>`, the chat's id. In between, `/search/new/<uuid>` for some seconds, with another uuid that is no id. Elsewhere Galamay reads nothing | Recorded; other pages **unconfirmed**: not visited |
| Signed out | The site needs an account: the question is taken, then the dialog "Sign in to continue using Perplexity" covers the page. Galamay tells it by that line (`states.signedOutText`) and reports you as signed out; it presses nothing | Recorded; the dialog's structure and `role="dialog"` **unconfirmed**; English only |
| Composer | A Lexical editor. Galamay writes with an `insertText` input event, then a paste of at most 4,000 bytes, as on Kimi | Typed text recorded; `insertText` with line breaks seen live; the paste **unconfirmed** |
| Send and stop | `button[aria-label="Submit"]`, disabled while empty; while a reply is written "Stop response (Esc)". The labels follow the page's language and no other mark was seen, so in another language neither is found and nothing is sent | Recorded in English; other languages **unconfirmed** |
| Message ids | None seen; messages are told apart by their place and text | Recorded |
| User text | Drawn as markdown (ticks as `code`), whole in the page behind "Show more". Read as a reply is read and compared by its letters | Recorded |
| Reply | `.prose` inside `div[data-workflow-final-text]`; paragraphs, lists and code boxes | Recorded |
| End of a reply | Submit is back and the buttons Copy, Share, Helpful, Not helpful, Fork and More actions come after the reply. Where they sit in the page was not recorded, so Galamay takes a reply as finished when the stop button is gone and the text stayed the same for 2 s. The suggestions added a second later are not part of the reply | Recorded end; the rule worked live |
| Code blocks | `pre > figure`: the tag in the caption ("text" for none), the whole text in `code`, a line of 1,638 characters included | Recorded; checked byte for byte in the fixtures |
| Web search | "Search" is pressed by default; the side panel says while it is. Galamay never presses it, nor "Computer" | Recorded; the marks of sources in a reply **unconfirmed** |
| Model | Not shown: the button reads "Model" when the site chooses | Recorded |
| Limit | A dialog "You've reached your free search limit", then the line "Your free searches will reset in a few hours" over the message box (`data-upsell-slot="ask.input"`); Submit is gone. Told by these words; Galamay presses nothing in either | Seen live on 2026-12-23; English only |
| Attaching, bot check, questions | Not seen | **Unconfirmed** |

## Qwen

Recorded on 2026-12-22 at `chat.qwen.ai`, signed in on a free account, in one
new chat. The spec (`apps/extension/src/providers/qwen.ts`) is tested against
fixtures rebuilt from that recording, and was corrected after first runs of
Galamay on the site the same day (see "Code boxes").

**Code boxes.** Qwen was left out before because of how it draws them. While a
reply is written, a box holds a plain `code` element with the exact text. Some
seconds after the reply (about 7 were seen) the site draws the box again as a
Monaco editor, which has no `code` element, draws only the lines inside its
own visible area, cuts very long lines and draws spaces as no-break spaces. A
tool request with a long file content in it is one long line, which is
exactly what Monaco cuts. So Galamay never reads the editor's lines. It keeps
the text of `code` while the site still has it (`codeBlock.redrawn`), and
takes it as whole only when it was read after the box's "streaming" class was
gone, or at the end of the reply (stop button gone, footer there), and no
editor stands there. The first runs showed that this is not enough: with a
quick model the site puts the editor in while the code is still being written,
beside a `code` element that has only its start, and that start was taken for
the whole. For a box with an editor Galamay now asks the page's own data: a
small script in the page's own world (`page-code.js`, on Qwen only) answers
with the text the site drew the box from. It only reads, and it is told
nothing. The text counts when every line the editor draws is in it. When a box
of a reply has no whole text, the reply is not passed on: no request in it runs, and the side panel says "Not passed on. A code block in the AI's
reply could not be read whole, so nothing in the reply was run. Ask the AI to
send it again."

**Terms and data.** Read Qwen's terms of use and privacy policy before using
Galamay there. Everything Galamay types into the chat (the instructions, and
results with the file names and file content the AI asked for) goes to Qwen
like any message you write. Where the site stores and processes what you
send, and whether it is used to train models, was not checked for this
document.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/` (a new chat) and `/c/<uuid>`; `/c/new-chat` for 1 to 2 s between them is no chat id. Elsewhere Galamay reads nothing | Recorded; other pages **unconfirmed**: not visited |
| Composer | `textarea.message-input-textarea`; Galamay sets its value | Recorded, line breaks included |
| Send and stop | `button.send-button` (disabled while empty, and not in the page on an empty start page); while a reply is written `button.stop-button` in its place | Recorded |
| User text | `p.user-message-content`: the text as typed, but only its first 10,240 characters (two pieces of 5,120), with the control `.chat-user-message-expand-toggle` beside it. That start is enough for Galamay to know its own message (`userText.cut`); it never presses the control | Seen live on 2026-12-23 with a result of 14,044 characters |
| Reply | The `.qwen-markdown` of `.phase-answer`; the thinking card before it (60 to 400 s were seen) is not read, and its "Skip" control is never pressed. Inline code is `code` | Recorded |
| End of a reply | The stop button gone and `.response-message-footer` there, and the text unchanged for 1.5 s | Recorded; the quiet time **unconfirmed live** |
| Code blocks | `pre.qwen-markdown-code`: the tag in its header (empty when none), the text in `.qwen-markdown-code-body code`, later a Monaco editor (see above) | Recorded; the fixtures check the text byte for byte. Whether the "streaming" class is still on a box at the end of a reply **unconfirmed** |
| Page title | "Qwen" for every page, so chats have no title | Recorded |
| Model | The label of the model picker (`[aria-label="Select Model"]`, for example "Qwen3.7-Plus") | Recorded |
| Stall | A reply that does not move for 10 minutes is told as needing you | Set for the long thinking |
| Attaching | A picture and a text file, read back by the AI | Seen live, 2026-12-25 |
| Signed out, limits, bot check, questions | Not recorded or not tried | **Unconfirmed** |

## Duck.ai

Recorded on 2026-12-22 at `duck.ai`, without an account, on the free model
GPT-6 Luna, in one chat of two messages. The spec
(`apps/extension/src/providers/duckai.ts`) is tested against fixtures built
from that recording. The same day two tasks went through on the site: a list, a
write with an approval and a read back in one request, and a search and a list
in two. The chat that `duckduckgo.com` may also
show was not looked at and is not supported.

**Terms and data.** Read DuckDuckGo's terms of use and privacy policy for
Duck.ai before using Galamay there. Everything Galamay types into the chat
(the instructions, and results with the file names and file content the AI
asked for) goes to Duck.ai, and from there to the provider of the model that
answers, like any message you write. Where it is stored and processed, and
whether it is used to train models, was not checked for this document.

**The site's own web search.** The AI there has a web search of the site's and
took it for Galamay's tools: three times of three it wrote one sentence, called
that search with nothing to search for, and the reply ended without a request.
On this site the instructions therefore say that Galamay's tools are not
functions of the site and that a reply that uses one starts with the code block
(`instruction_line` in `crates/galamay-engine/src/sites.rs`). With that line two
new chats of two went through, a list and a search. In the next message of one
of them, which asked for a command, the AI searched the web many times for how
Galamay's tools work, gave up, and the free limit of the day was used up. The
line now forbids that too; **not tried yet** in this form. If it happens all the
same, tell the AI to start its reply with the galamay code block.

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | The path `/` only. A chat's id is in the query, `/?chatID=<uuid>`; anything else there is a new chat. Elsewhere Galamay reads nothing | Recorded; the address changes about 1.3 s after the first send, before the reply; seen live |
| Signed out | No account is needed, so no state is told for it | Recorded |
| Composer | `textarea[name="user-prompt"]`; Galamay sets its value and clicks Send | Recorded, line breaks included; Enter sends, seen live |
| Send | The submit button of the composer's form, so that it is found in any language, else the submit button labelled "Send" | Recorded with the label; the form, and that it holds no other submit button, **unconfirmed**: the fixtures are built that way |
| Stop | `button[aria-label="Stop generating"]`. It is always in the page and enabled only while a reply is written. Only the English label tells it: in another language of the page, no reply is taken as finished and none is passed on, and after three minutes the chat is told as needing you | Recorded in English; other languages **unconfirmed** |
| Rows | A user's row is `[data-testid="user-message"]`, a reply's has `id` with `assistant-message-` in it. No list around them is named, so the element that holds the user rows is taken | Recorded |
| User text | One paragraph with one text, exactly as typed; the screen reader heading and the buttons are left out | Recorded |
| Reply | `[data-citation-scope="true"]` of the row marked `data-activeresponse="true"`. The "Duck.ai said" heading and the model's name are not part of it. Inline code is `code` | Recorded; that a turn can hold more than one answer, and what that looks like, **unconfirmed**. Headings, tables, bold and links in a reply were not recorded |
| End of a reply | The Stop button disabled again and the text unchanged for 1.2 s. The row of actions under a reply is there while it is still written, so it is no sign | Recorded with one model, whose text came all at once; a model that streams **unconfirmed** |
| Code blocks | `[data-streamdown="code-block"]` with the tag in `data-language`. `code` holds one element per line with no line break between them; Galamay joins them (`codeBlock.linePerElement`) | Recorded; checked byte for byte in the fixtures. Whether an empty line is an empty element or one with a line break **unconfirmed**: both are read |
| Page title | A long name on the start page, which is no title; later the chat's title alone | Recorded |
| Model | The heading over the last reply ("GPT-6 Luna"). None before the first reply: the picker of the start page writes the name shorter ("6 Luna"), so the first reply would look like a change of the model | Recorded |
| Never pressed | Only Send and Stop. "2nd Opinion", "Switch model", the model picker, the reasoning button and the attach button are never pressed | Recorded; not pressed |
| Status chip | 72 px from the top, below the chat's title and the line on privacy; in the usual place it covered the title | Seen live; the new place not yet |
| Attaching | A file input and an attach button are there | Recorded; attaching **unconfirmed**: not tried |
| Daily limit | `[data-testid="UsageLimitBanner"]` over the chat ("Daily limit reached, resets in 16h") while the message box is locked and no reply is written | Seen live, 2026-12-22 |
| Bot check, questions, a stopped reply | Not seen, so none is told | **Unconfirmed** |

## The chosen model

Where a site's spec says where the page shows the name of the chosen model
(`model`), Galamay shows it with the chat and says when it changes while a
task runs. It only reads it. It is the label of the model picker:

| Site | Read from | Seen |
|---|---|---|
| Mistral Le Chat | `button[aria-label="Choose model"]` | Recorded pages |
| Gemini | `[data-test-id="bard-mode-menu-button"] .picker-primary-text` | Live start page, 2026-12-22 |
| AI Studio | `ms-model-selector .model-selector-card .title` | Live start page, 2026-12-22 |
| Grok | `#model-select-trigger` | Live start page, 2026-12-22 |
| claude.ai | `[data-testid="model-selector-dropdown"] .truncate` | Live start page, 2026-12-22 |
| Kimi | `.current-model .model-name` | Live start page, 2026-12-22 |
| T3 Chat | `button[aria-label^="Select model"]` | Live start page, 2026-12-22 (English page) |
| Qwen | `[aria-label="Select Model"]` | Recorded chat, 2026-12-22 |
| Z.ai | The first line of `button.modelSelectorButton`, without the effort under it | Recorded chat, 2026-12-22 |
| Duck.ai | The heading over the last reply (`div[id^="heading-"]`) | Recorded chat, 2026-12-22 |

ChatGPT (a free account), DeepSeek and OpenRouter showed no name of a chosen
model on their start pages that day, and Perplexity's button reads "Model" when
the site chooses, so they say none. That the name follows
a change of the model was tested on small samples only, not on the sites.

## Page titles and a tab in the background

Two things the adapter does on every site, seen live on 2026-12-15.

**Chat titles.** A chat's title is read from the page's title with the
site's name taken off the end. It is no title when the address has no chat
id yet (a new chat), when it is one of the site's own page names (`noTitle`,
exact names, and `noTitlePattern`, one pattern from the start of the title,
in a site's spec), or when it is only the site's name. An empty title is
still told, as "no title", so an old wrong one is cleared. Listed so far:
claude.ai "New chat", DeepSeek, OpenRouter and Mistral (one name each, in
their sections), Kimi (a pattern). The saved pages of the other sites show
no default page title beyond the site's name (Gemini's "Google Gemini" is
already a site name there); a site's start page name seen live is to be
added the same way.

**A tab in the background.** Several sites stop drawing while the chat's tab
is not the one in front (DeepSeek drew a sent message only after 26 minutes,
when the tab was looked at; Mistral, T3 Chat and OpenRouter went from busy to
needs the user exactly 90 s after a send). While the tab is hidden
(`document.visibilityState`) the adapter does not judge the page by what it
draws: the stall rule, a send not seen sent (no site check failure) and a
message box or list not found do not report a broken page, and the trace says
so (`tab hidden`, `aside stall why=tab_hidden`). The state stays as it was
(a reply awaited stays "busy"). When the tab is shown again the stall is
cleared and its wait starts anew, the page is read at once for a reply
drawn meanwhile (the recheck, not its timer, a second reading 0.3 s later)
and the state is judged again. The side panel says "This chat's page is
not on screen: its tab is in the background, or another window covers the
browser. Show it so the site goes on." while something waits for the page.
Nothing keeps the site awake: no sound, no pretended focus, no tab switching.
The app is told that the tab is hidden (`chat_page` `hidden`, protocol section
3): while a task waits for the AI or the chat in such a tab, its activity
carries `why: tab_hidden` and Home and the task's page say the same words as the
side panel. The states themselves are unchanged.

**Galamay's own messages in a hidden tab.** A site may do nothing that can be
seen with a press of its send button until the tab is shown (Z.ai), or send the
message and draw its row empty until then (Qwen). So a
result or an instruction that was pressed there and not seen sent is neither
judged as failed nor pressed a second time: the page tells the background that
it waits (`parked`), the task goes on waiting, and the app hears `chat_busy`
for anything else meant for that chat. When the tab is shown the message is
seen sent, or, if its text still stands in the box after 20 seconds, pressed again. Seen live on
Qwen on 2026-12-22: pressed once, sent once, and the task went on when the tab
was shown. Seen live on Z.ai on 2026-12-23: a result of 7,084 characters, sent
once, and taken up when the tab was shown.

**A slow page.** The text can stay in the box long after the page took the press:
on 2026-12-25, on a very busy computer, Gemini made a chat of each of three presses
of one message. So the button is pressed a second time, and never a third, after 5 seconds and only on a page
that runs well. One that froze since the press, or was in the background, gets
20 seconds.

**A reply that ends in a hidden tab.** Qwen stops drawing there part of the way
and still shows the reply as finished: a request of 120 characters was read as
37 (seen live; it could not be read as a request, so nothing ran). On a site
marked `drawsOnlyShown` a reply that ends while the tab is hidden is read only
once the tab is shown and the text has held still. So on Qwen a task goes on
only while its tab is shown. Z.ai (seen live on 2026-12-23) may leave
a reply undrawn in a hidden tab, with its Stop button still there: the reply
counts as still being written, and it is read as soon as the tab is shown. Other sites were not checked for this.

**A message sent into a hidden tab.** When the control tool `galamay_chat_send`
types a message and the page takes it, the page waits up to 28 s to see the
message appear. In a hidden tab it may not. The page then answers `delivery`
with `taken_tab_hidden` instead of `not_sent`: the text was sent or is on its
way, and the control tool answers `sent: true` with `waiting: tab_hidden`. The
text is never typed again, by the extension or the engine, when the tab is
shown.

**A reply is not reported while it is still being drawn.** A site may show a
reply as finished (the stop control gone, the action bar there) while a code
box of it is still empty; DeepSeek and T3 Chat did so on 2026-12-15, and the
app was given a block with no code. Whatever the site's own end-of-reply
rule says, Galamay holds the reply back while a code box of it (the spec's
`codeBlock.block`, else a `pre`) has no code in it, and, on a site without
`settleAfterDone` (which has its own quiet time), while its text changed
within the last 1.2 s after it looked finished. It reads the page again on
the next change or timer, for at most 20 s from the first hold, and then
reports the reply as it is. The trace says `reply_held why=empty_block` or
`why=changing` once, and `reply_reported ... waited=<ms>`; `done_marker`
tells the reply's length and where the marker was found (`in=reply`, or
`in=turn` inside the turn wrapper the spec names). A reply that really ends
with an empty code box is reported 20 s late.

A finished reply whose words are the same as the last reply reported in the
same chat, for another turn, is held for 2.5 s too (`reply_held
why=same_as_last`), then reported whatever it says. ChatGPT showed an earlier
reply for a moment in the place of a new one on 2026-12-15 (see its section).

**A message the site took and has not drawn.** When the message box is empty
after the press and the address got a chat id it did not have, or the stop
control showed, the site has taken the message. Galamay does not answer
`not_sent` at 10 s then, but waits for the message's row, up to 28 s from
the start of the send (`SEND_TAKEN_WAIT_MS`; the engine counts a send as
unanswered after 30 s), and the row is taken as the message sent. The
trace says `send taken why=id_arrived` or `why=stop_shown`. While it waits,
a missing message list or message box is not reported as a problem. The
message's row is still taken as sent for 60 s after the press, also after
the answer `not_sent`.

**A notice in the row of a message** (2026-12-15). A site may write the
notice for a refused message in that message's row, under the bubble
(DeepSeek, and OpenRouter in the reply's row). `states.messageCapText` told
by its words, with `inRow: true`, handles that: an element the `selector`
names, shown, with fewer than 300 characters, whose text matches `pattern`
(case does not matter). It does not count when it is inside the words of a
user or assistant message (the spec's `userText`, else `userMessage`, and
`assistantContent`, else `assistantMessage`), so a message that quotes the
notice does not trip it; the rest of the row is not left out. It counts only
when no user or assistant message comes after it: an older notice stays in
the page after the chat has gone on and must not hold the state. Without
`inRow` the whole row of a message is left out (Mistral). The state is
`message_cap`. English wording only, unconfirmed in other languages.

**A send again after a short speed limit** (2026-12-15). Some limit notices
pass in a short time: DeepSeek "Messages too frequent" and OpenRouter "Rate
limit exceeded". Their specs say so with `states.messageCapText.retry`
(`afterMs` 20,000, `times` 3; `control` and `whileShown` optional). The quotas of Mistral,
claude.ai and ChatGPT have no `retry` and are never tried again. The
behaviour (`apps/extension/src/content/cap-retry.ts`):

- The notice must show within 30 s of a message Galamay itself sent (a
  result). A notice after the user's own message, or later, is left alone.
- Galamay then waits `afterMs`, and twice as long for each further try (20 s,
  40 s, 80 s: three tries at most). While it waits, the chip and the side
  panel say how long ("Waiting to send the results again, in 18 s: the site
  limits how fast messages come (try 1 of 3)") and the page is not reported as
  needing the user.
- At the end of each wait it types the same message again only when the page
  no longer shows the notice, or when the site's own retry control
  (`retry.control`, a selector; none is set for any site yet) is shown and
  enabled, or when the spec sets `retry.whileShown: true`. It never presses
  that control or any other of the site's controls for this (`neverPress`
  stays). When the notice is still there, the site offers nothing and
  `whileShown` is not set, it waits for the next try and sends nothing.
- `whileShown: true` is for a site whose notice stays in the row of the
  refused message until another message comes, so that it would never be
  gone (DeepSeek and OpenRouter set it). At the end of each wait the message
  is then typed again although the notice is still shown. A notice that shows
  for the new message starts the next, longer wait (20 s, 40 s, 80 s); the
  notice of the old row is no longer counted once a newer row is there.
- Nothing is typed again when a reply came for the message, when a reply is
  being written, when the user spoke, when the chat changed, or when the page
  shows a bot check, a sign-in, a question of the site or an error.
- After the last try the state is `message_cap`, as without this.

DeepSeek's and OpenRouter's notices stay under the refused message until
another message comes, which is why both set `whileShown`; the controller
does not wait for them to go. Not yet seen live: whether the sites take the
message the second or third time, and whether 20 s, 40 s and 80 s are the
right waits. To be settled by a live run (the times, and the control's
selector if a site offers a retry).

**A bot check among hidden frames** (2026-12-15). `states.captcha` holds
when any element it matches is shown. A site that keeps a hidden copy of the
check for every message sent (T3 Chat) would otherwise be judged by the
first copy, which is hidden. When the check is shown by an attribute of an
element that is already in the page, the spec names that attribute in
`observe`, or the change is not seen until something else on the page
changes.

**The chip says "needs you".** While the site waits for the user, the chip
on the page says "needs you" in place of "idle", "working" or "paused", with
its reason after the word; "needs approval", "not sent", "off" and "not
in use" stay. The reason comes from the adapter's state, one table
(`NEEDS_YOU_WORDS` in `src/shared/activity.ts`), also used for the side
panel:

| State | Reason shown |
| --- | --- |
| `captcha` | The site is checking that you are a person |
| `needs_user` | The site is asking something |
| `message_cap` | The site's message limit is reached |
| `signed_out` | Signed out of the site |

**The chip says "file waiting".** A file the user attached with "Attach a
page" may still be in the message box, so Galamay types nothing on that page
until a new message of the user is on it (the extension's
[README](../apps/extension/README.md#attach-a-page)). "New" is read from the
messages the spec's `userMessage` finds. Which sites draw such an element for
a message with a file and no text has not been recorded: where one does not,
the hold stays until "The file is gone" or a new page.

**What "Attach a page" may still take.** Text in the colour of its
background, text covered by something else and text far to the right of a
page may be read. A short token in a path, or one of letters only, is not
masked in the address.

## Galamay's text collapsed in the chat

The instruction block and the results Galamay types are shown as one line
with a Show button (the extension's
[README](../apps/extension/README.md#galamays-text-collapsed-in-the-chat)).
No recording shows a sent instruction block or results message as a site
draws it, so on every site this is **unconfirmed live**: the tests draw
those messages the way each site was recorded drawing a sent message with
several lines, inside a copy of a recorded user message.

| Site | Message text | First message (block and the user's words) | Backed by |
| --- | --- | --- | --- |
| Google AI Studio | `.turn-content ms-prompt-chunk`, drawn as markdown | The block's paragraphs, lists and code box are collapsed; the user's paragraph stays. As on claude.ai, the chip of a results message says "Galamay results" after a reload | Plain message recorded; the block's code fence seen live drawn as a code box; **unconfirmed live** |
| Gemini | `.query-text`, one `p.query-text-line` per line; Task design: `div[dir] > div:first-child`, one `p` per line | The block's lines are collapsed; the user's lines stay | Lines recorded; **unconfirmed live** |
| ChatGPT | `div[dir="auto"]`, one text (a fence as `pre > code`; a long message cut, 2026-12-15) | The whole message is hidden behind the chip; the user's words are shown after it, taken from the text Galamay sent when the page cut the message | One text recorded; the cut seen live and in a saved page; **unconfirmed live** as a collapsed chip |
| Grok | `[data-bubble-text]`, one text drawn as markdown (a fence as a code card, 2026-12-15) | The whole message is hidden behind the chip; the user's words are shown after it | One text recorded; the markdown drawing seen live and in a saved page; **unconfirmed live** as a collapsed chip |
| claude.ai | `[data-testid="user-message"]`, drawn as markdown: `span > div` holds one `p` per paragraph, a `ul`, a plain code box (2026-12-15; before, the `p` were directly in the message) | The block's lines (the children of that `div`) are collapsed; the user's paragraph stays. A results message is collapsed whole. Without its line breaks the chip of a results message says "Galamay results" after a reload | Seen live and in a saved page (2026-12-15); the chip itself **unconfirmed live** |
| DeepSeek | `.ds-collapsible-text`, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| Mistral Le Chat | The turn's read-only editor, one `p` per line | The block's lines are collapsed; the user's lines stay | Lines recorded; **unconfirmed live** |
| Kimi | `.user-content__text`, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| OpenRouter | The bubble's collapse region, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| T3 Chat | The message's `.prose`, drawn as markdown (2026-12-15; before, one paragraph with `<br>`) | The block's lines (the children of `.prose`) are collapsed; the user's paragraph stays. A results message is collapsed whole | Seen in a saved page; the chip itself **unconfirmed live** |
| Z.ai | `[data-user-bubble="true"]`, one text | The whole message is hidden behind the chip; the user's words are shown after it | Seen live, 2026-12-22 |
| Perplexity | `div.whitespace-pre-wrap`, drawn as markdown | The whole message is hidden behind the chip; the user's words are shown after it | Seen live, 2026-12-22 |
| Qwen | `p.user-message-content`, one text | The whole message is hidden behind the chip; the user's words are shown after it | Seen live, 2026-12-22 |
| Duck.ai | The one paragraph of the user's row, one text | The whole message is hidden behind the chip; the user's words are shown after it | Seen live, 2026-12-22 |

A results message is collapsed whole on every site.

The AI's request blocks are collapsed too: the site's whole code box in a
finished reply (`fold.request`), when its code reads as a request; the prose
stays. The recordings of a finished reply holding a galamay block show each
box, so the selectors are recorded, but the collapsed box was never seen on
a live page.

| Site | Code box collapsed (`fold.request`) | Backed by |
| --- | --- | --- |
| Google AI Studio | `ms-code-block`, with its expansion header | Recorded (finished-galamay); **unconfirmed live** |
| Gemini | `code-block`, with its "Code snippet" header; Task design: a `pre` | Recorded (finished-galamay); the Task design's box **unconfirmed** (see above) |
| ChatGPT | `[data-code-block]`, with its header and buttons | Recorded (finished-galamay); **unconfirmed live** |
| Grok | `[data-markdown-code]`, with its label and Copy button | Recorded (finished-galamay); **unconfirmed live** |
| claude.ai | `div[role="group"]:has(pre)`, with its label and Copy button | Recorded (finished-galamay); **unconfirmed live** |
| DeepSeek | `.md-code-block`, with its banner, Copy and Download | Recorded (finished-galamay); **unconfirmed live** |
| Mistral Le Chat | `.markdown-fenced-code-root`, with its header and Copy | Recorded (finished-galamay); **unconfirmed live** |
| Kimi | `.segment-code`, with its label and Copy | Recorded (finished-galamay); **unconfirmed live** |
| OpenRouter | `[class~="group/codeblock"]`, with its header | Recorded (finished-galamay); **unconfirmed live** |
| T3 Chat | The block around the label and `div.shiki`, with Download, wrap and Copy | Recorded (finished-galamay); **unconfirmed live** |
| Z.ai | The box with its label and Copy button | Seen live, 2026-12-22 |
| Perplexity | `pre.not-prose`, with its caption and buttons | Seen live, 2026-12-22 |
| Qwen | `pre.qwen-markdown-code`, with its header; drawn again as an editor the box keeps its chip | Seen live, 2026-12-22 |
| Duck.ai | `[data-streamdown="code-block"]`, with its header and buttons | Seen live, 2026-12-22 |

## Pacing

Galamay holds its own messages (a result after a reply) so that two of them
are never closer than a shortest time, per site. Your own messages and the
instructions that go in front of your first message are never held. The
extension's side panel shows the time for the site of the current tab, in
seconds, and you can change it (0 to 60); a change you make is kept for that
site and replaces the default.

Each message waits that time and then a little more, up to a quarter of it,
chosen at random for each send, so the messages do not come at a fixed
rhythm. The time is a shortest one: the random part is only ever added.

Defaults, set on 2026-12-15 after a live test, **first guesses to be tuned**
once more live runs show where each site's limit is:

| Site | Default | Why |
| --- | --- | --- |
| DeepSeek | 4 s | Answered "Messages too frequent" after about ten results sent seconds apart |
| Kimi | 4 s | Showed a "too many people" dialog after about twenty |
| T3 Chat | 4 s | Showed a bot check after about six |
| Every other site | 2 s | Not seen to refuse |

OpenRouter's free models have a stricter limit than its paid ones, but
Galamay does not read which model a chat uses, so OpenRouter keeps the 2 s of
the other sites.

## When the instructions cannot go in

Galamay puts its instructions in front of the first message you send in a
chat. If a site's message box does not take them as text, or turns them
into an attached file, your message is not sent: your text is put back in
the message box, the side panel says the message was not sent and why, and
the chip on the page reads "not sent" for a short while. Send the message
again. If it keeps happening, the site may have changed. Text the app asks
Galamay to type is never sent in part or as a file either; the app is told
`not_inserted` or `pasted_as_attachment`.

## Checking a site by hand

Do this with the development build or a production build, a paired Galamay
app, and a chat on the site you are allowed to use. Use a folder with
nothing in it you care about. At the top of the side panel choose "Every chat":
a new install starts with "Only when I ask", which puts no instruction block
into a chat by itself.

1. Open a new chat. The side panel names the site and says Ready.
2. Open a page of the site that is not a chat (for example its library). The
   side panel says it is not a chat page. Go back to a new chat.
3. Ask for something that needs your files ("List the files in my test
   folder"). Check that the instruction block went in front of your message
   once, with every line, and that your message was sent.
4. Wait for the reply with a tool call. The side panel shows the request;
   allow it. Check that the results were typed into the composer as text
   (not as an attached file) with every line, sent, and answered.
5. Ask for a reply with a JSON block holding `\n` and `&amp;`. Check in the
   app's task view that the text Galamay read matches the reply exactly.
6. Ask for 120 numbers, one per line. Check that the reply was reported only
   when the page had finished writing it (all 120 lines).
7. Ask for a bulleted list, a numbered list and a sentence with inline code.
   Check that the text Galamay read has `- `, `1. ` and backticks.
8. Stop a reply with the site's stop control. Check that it is reported as
   not complete.
9. Run a reply again (regenerate or rerun). Check that the side panel says
   the new answer was not used when its turn was already acted on.
10. Start a new chat with the site's own button. Check that the instruction
    block goes in again with the first message.
11. Reload the page while a reply is being written. Check that the reply is
    reported once, when it finishes.
12. Choose "Off" under "Galamay works in" at the top of the side panel. The
    chip says off. Open a new chat and send a message with Enter (Ctrl+Enter
    on AI Studio), then one with the send button: both go out exactly as
    typed, with no instruction block, and the app's task view shows nothing
    new. Choose "Every chat" and send a message in the same chat: the block
    goes in front of it once, and the next message goes out without it.
    Then do the same with "On <site>" only. Then choose "Only when I ask":
    the chip says not in use and a message goes out as typed; choose "Use
    Galamay in this chat" (also with Tab and Enter) and send one: the block
    goes in front of it once. Reload: the chat is still in use. Choose
    "Stop using Galamay in this chat": the chip says not in use again. In a
    new chat, choose "Use Galamay in this chat" before the first message:
    after it is sent and the address shows the chat's id, the chat is still
    in use.
13. Collapsing. After step 4, check that the first message shows the line
    "Galamay instructions" with Show in place of the block (ChatGPT and
    Grok: the message is shown whole) and that your own words are shown,
    and that the results message shows "Galamay: 1 result, List a folder: done" with
    Show. Press Show and Hide with the mouse and with Tab and Enter; Show
    reveals the message exactly as it was sent. Check the line in the
    site's light and dark theme, and that it is no wider than the message.
    Reload the page: the messages are collapsed again. Check that the reply
    of step 4 shows its prose, and its code box as the line "Galamay
    request: List a folder" with Show, and that the box was shown whole while the
    reply was being written. Check that the Galamay mark at the start of
    each line and of the status chip is sharp and visible in the site's
    light and dark theme. Turn off "Collapse Galamay's text in the chat" in
    the side panel: everything is shown whole at once. Write down which site
    showed what, and change "unconfirmed live" above only for what was
    seen.
14. On AI Studio: press Enter in the composer (a new line, no send), then
    Ctrl+Enter (a send with the instruction block in front). Check that the
    side panel shows the message and then the reply, and that the next
    message goes out without the block. Have a tool read a file with a
    fenced code block in it and check that the results are sent once and
    answered.
15. On Gemini and ChatGPT: check that the first message's chat id arrived
    (the address changes to the chat's own) and that the conversation went
    on in the same task.
16. On claude.ai: have Galamay type a result longer than 4,000 characters.
    Check that it went in as text, not as a "Pasted" attachment.
17. On Grok: check that a usage limit notice, if one appears, is shown as the
    message limit in the side panel.

Write down the date, the browser and its version, and anything that
differed. A difference in the page's structure means the spec needs a new
recording before it is changed.

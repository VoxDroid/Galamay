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
| Google AI Studio | `https://aistudio.google.com` | `/prompts/...`, with or without `/u/<n>/` | Fixtures and browser tests; observed by hand on 2026-12-09; failed when run live that day, fixed since, not run live again | Generic (not yet confirmed live) |
| Gemini | `https://gemini.google.com` | `/app`, `/app/<id>`, with or without `/u/<n>/` | Fixtures and browser tests; observed by hand and run live on 2026-12-09 | Generic (not yet confirmed live) |
| ChatGPT | `https://chatgpt.com` | `/`, `/c/<id>` | Fixtures and browser tests; observed by hand and run live on 2026-12-09 | Generic (not yet confirmed live) |
| Grok | `https://grok.com` | `/`, `/c/<id>` | Fixtures and browser tests; observed by hand and run live on 2026-12-09 | Generic (not yet confirmed live) |
| claude.ai | `https://claude.ai` | `/new`, `/chat/<id>` | Fixtures and browser tests; observed by hand and run live on 2026-12-09 | Recorded (paste; not yet confirmed live), then generic |
| DeepSeek | `https://chat.deepseek.com` | `/`, `/a/chat/s/<id>` | Fixtures and unit tests; browser tests written, not run yet; observed by hand on 2026-12-09; **not run live** | Generic (not yet confirmed live) |
| Mistral Le Chat | `https://chat.mistral.ai` | `/work`, `/work/<id>` | Fixtures and unit tests; browser tests written, not run yet; observed by hand on 2026-12-09; **not run live** | Generic (not yet confirmed live) |
| Kimi | `https://www.kimi.ai` | `/`, `/chat/<id>` | Fixtures and unit tests; browser tests written, not run yet; observed by hand on 2026-12-09; **not run live** | Generic (not yet confirmed live) |
| OpenRouter | `https://openrouter.ai` | `/chat`, `/chat?room=<id>` | Fixtures and unit tests; browser tests written, not run yet; observed by hand on 2026-12-09; **not run live** | Recorded (paste; not yet confirmed live), then generic |
| T3 Chat | `https://t3.chat` | `/`, `/chat/<id>` | Fixtures and unit tests; browser tests written, not run yet; observed by hand on 2026-12-09; **not run live** | Refused by the site for non-subscribers (its own page says so); the generic chain tries and reports the refusal |

Attaching files (files a connected server returns, protocol section 3, "Attachments"): a **recorded** way is one a recording shows, tried first; **generic** is the chain in `src/content/attach.ts` (the site's file input, then a paste, then a drop, each once; a file counts only when the page shows it next to the composer and no error turns it down). The chain is tried on every site, after a recorded way that did not work. When nothing takes every file, nothing is sent and the app is told what was tried. No site's attaching has been confirmed live yet.

Recorded, not yet in the build: Perplexity.
Recorded and left out: Qwen (its code blocks cannot be read reliably, see
"Qwen: left out" below). Recorded in part and left out: Z.ai (the free model
was at capacity and gave no reply). Not recorded: Microsoft Copilot.

### What "level of testing" means

- **Observed by hand.** On 2026-12-09 each site was used by hand in a
  signed-in browser, in up to three rounds: prompts were sent, and the
  page's structure, its timings and how its composer takes text were
  written down. Sites change their pages often; nothing here says a site
  still looks the same today.
- **Run live.** Later on 2026-12-09 Galamay itself was run by hand on each
  of the five sites, with a paired app. On Gemini, ChatGPT, Grok and
  claude.ai it worked. On AI Studio it did not: the user's message was never
  recognised as sent (see the AI Studio section), so the instruction block
  went in front of every message and no reply was passed on. That is fixed
  and covered by tests built from what the live page did, but AI Studio has
  not been run live again since.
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
| Signed out, bot check | Not mapped | **Unconfirmed**: an unknown account index redirects to a signed-in account, and no one signed out to look |
| Trusted Types | Galamay writes no HTML into pages on any site | **Unconfirmed** whether enforced here: the page has a nonce-based policy, and no probe was made; assumed enforced, as on AI Studio |

**A second design.** Gemini is reported to have a second design of its chat
page with a Lexical editor. Every recording, on two accounts, showed only
the Quill design above, and only that one is supported. On another design
Galamay does not find its composer, does nothing, and the side panel says it
cannot find the message box. Where an element with `data-lexical-editor` is
shown, the side panel names the page as a design Galamay does not support;
that selector is **unconfirmed**, as the design itself was never recorded.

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
| Message list | `[data-virtualized-turn]`, one per exchange; none exists before the first message | Recorded |
| User text | `[data-user-message-bubble] div[dir="auto"]` | Recorded |
| Replies | `[data-chatgpt-assistant-response]`, text in `[data-dil-response]` while streaming and when done | Recorded |
| End of a reply | `[data-response-body]` appears in one change with the final-response flag and Stop going, 1.1 to 1.35 s after the text is complete | Recorded timings (P2, P3) |
| Code blocks | Two renderers. Plain: `code[data-language]` in `[data-code-block-source]`, no `pre`. Highlighted: the exact code in the `data-chatgpt-copy-code` attribute, the language only as a display label. `plaintext` is written as an untagged fence | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | Literal line breaks inside one paragraph | Recorded (P3) |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Turns out of view | Unmounted by the page; Galamay follows the newest turn and never counts turns by what is drawn | Recorded |
| Signed out, bot check, message limit | Not mapped | **Unconfirmed**: not seen |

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
| Messages | Rows `div#response-<uuid>`; the user's row has `data-user-message-row`, its exact text in `[data-bubble-text]`; the reply's text is `[data-response-markdown]` | Recorded |
| End of a reply | The footer actions appear when Stop goes, while the text grows for up to 0.4 s more, so the reply ends when the footer is there, Stop is gone, and the text has not changed for 1 s | Recorded timings (P1 to P3) |
| Code blocks | `[data-markdown-code]`, code `pre > code`. The language is only a display label: "Galamay", "JSON", "Text" (none); written as `galamay`, `json` and an untagged fence | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | `<br>` inside a paragraph | Recorded (P3) |
| Usage limit | `[data-testid="usage-limit-notice"]` in place of a reply: reported as the message limit, never clicked | Recorded (first round) |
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
| Usage banner | "You've used N% of your weekly limit" above the composer does not block it and is not a message limit | Recorded at up to 63%; what the page shows at 100% is **unconfirmed** |
| Lists and inline code | Read as markdown lists and backticks (`code` without a `language-` class) | **Unconfirmed**: not produced |
| Signed out, bot check | Not mapped | **Unconfirmed**: not seen |

Known limits:

- Text left in the composer comes back after a reload; Galamay then refuses
  to type into it until it is empty, as on every site.
- Long chats are likely drawn only in part (the page sizes rows for that);
  this was not seen with four turns.

## DeepSeek

Observed by hand on 2026-12-09 in one new chat with six messages, on the
free default model. Galamay has **not been run live** on DeepSeek.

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
| Composer | The textarea `textarea[name="search"]`; its value set through the element's setter plus an `input` event | Recorded: exact with 5 lines and with 12,000 characters, no attachment |
| No paste | A paste of more than 2,000 characters becomes a file chip, so Galamay never pastes | Recorded |
| Longest message | 40,000 characters. A results message that is longer is refused before anything is typed, and the app is told why in plain words | The cap was reported for free input; the recording typed 12,000 characters without reaching one. **Unconfirmed** exactly |
| Send and stop | Enter sends. One round control with no label: Send while text waits in the composer; while the reply is awaited it is disabled with a spinner, and while it is written it is enabled with the composer empty. Galamay reads it as stop only with the composer empty or the spinner shown | Recorded classes and states |
| Stop clicked | Galamay's Stop and the user's click on the control while a reply is written | **Unconfirmed**: the click itself was not tried. A user who types into the composer while a reply is written and then clicks the control may be taken as sending |
| Message list | A virtualised list: only the turns on screen are in the page, older turns leave it. Each turn is an item with `data-virtual-list-item-key` | Recorded |
| Outline on the right | A second, narrow list repeats every user message without that attribute; it is never read | Recorded |
| Messages | The user's text is `.ds-collapsible-text > div > span`, one text with its line breaks, not drawn as markdown; the reply is `.ds-markdown` | Recorded (a 40-line message read back exactly) |
| End of a reply | The action bar (with "Read aloud") comes in the same change in which the control goes back to disabled Send; the text does not change after that. The reply ends when the bar is there and the text has been quiet for 0.3 s | Recorded timings (P2 to P4) |
| Code blocks | `.md-code-block`; the code is the text of `pre` (there is no `code` element). The language is only the banner text, beside Copy and Download, which are left out; "text" means none | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks, lists, inline code | `<br>` inside a paragraph; list markers drawn by CSS; inline code in `code` | Recorded |
| Web search | The page's Search switch (labelled "Search" or "Smart Search", depending on the load) is on after every page load and stays off within the page once switched off. While it is on, the side panel says the AI may mix web content into its replies. Galamay never clicks it | Recorded: on after each of two reloads |
| DeepThink | Output of the thinking mode is not read specially | **Unconfirmed**: stayed off in every message |
| Signed out, bot check, limits | Not mapped | **Unconfirmed**: none seen |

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
it may change again soon. Galamay has **not been run live** on it.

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
new chat with four messages, and once more on the new-chat page. Galamay
has **not been run live** on it. Only `www.kimi.ai` is supported:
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
| Signed out, bot check, limits | Not mapped. On www.kimi.com a signed-out send opens a sign-in dialog | **Unconfirmed** on www.kimi.ai |

## OpenRouter

Observed by hand on 2026-12-09 at `openrouter.ai/chat` with a signed-in
account: first the composer alone, then one room with a free model ("Muse
Ember 1.1 (free)") and four messages, and the new-room page. Galamay has
**not been run live** on it.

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
| Signed out, limits, credits | Not mapped. An "Insufficient credits" dialog is in the page and never opened | **Unconfirmed** |

## T3 Chat

Observed by hand on 2026-12-09 at `t3.chat` with a free account, in one new
chat with four messages, and once more on the new-chat page. Galamay has
**not been run live** on it.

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
| Chat id | The page makes it and puts `/chat/<uuid>` in the address about 40 ms after the send | Recorded |
| Composer | `#chat-input-form textarea#chat-input`; Galamay sets its value | Recorded: setting the value works, 12,000 characters included; a paste of 12,000 characters becomes an attachment, so a paste is never used |
| Send and stop | Enter sends. The submit button reads "Send message" with text; while a reply is written "Cancel message" takes its place (it reads "Loading conversation..." for the first 250 ms or so) | Recorded |
| Message list | `#chat-scroll-container div[role="log"]`, there before the first message with a welcome block in it; only rows with `data-message-id` are messages. 2026-12-15: seen in a saved page, the log sits one level deeper | Recorded (round 3); the deeper place seen in a saved page |
| User text | The message's `.prose`; line breaks are `<br>` with no line break character | Recorded (P4) |
| Reply | The `[role="article"][aria-label="Assistant message"]`; hidden headings ("Assistant reply") and buttons are not read. Its row comes only with the first words, about 4 s after the send | Recorded |
| End of a reply | No marker of its own: Cancel is gone and the text has not changed for 0.3 s | Recorded timings (P1 to P4) |
| Code blocks | Shiki: `pre.shiki > code`, one line element per line and an empty last one, so one line break at the end is removed; the tag is `data-language-id` on the label, "text" for none | Recorded and checked byte for byte (P1, P2, P4) |
| Long replies | 120 lines in one paragraph | **Unconfirmed**: the model declined |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced |
| Stop clicked | Galamay's Stop clicks "Cancel message" | **Unconfirmed**: not tried |
| Free plan | Web search and attachments are not available on it | Recorded (the composer's labels) |
| Signed out, limits | Not mapped | **Unconfirmed** |
| Brave | Brave's content blocker brings a banner asking to allow the site; the chat worked without that | Recorded; other browsers not tried |

## Qwen: left out

Qwen (`chat.qwen.ai`) was recorded on 2026-12-09 with four messages, and is
**not supported**. Its code blocks are drawn in two ways. While a reply is
written, and while a block is off screen, the code is a plain `code`
element and reads back exactly. A block near the screen is redrawn as a
Monaco editor, which has no `code` element: only its drawn lines can be
read. Monaco draws only the lines inside its own visible area and cuts very
long lines, and it draws spaces as no-break spaces. The recorded blocks
were three lines long and read back exactly, but a request block with a
long file content in it is one long line, which is exactly what Monaco
cuts, and a finished reply is on screen when Galamay reads it. Galamay
cannot tell a cut line from a whole one, so it would pass on a request it
did not read in full. Until a way to read the whole code is found and
recorded, Galamay does nothing on Qwen.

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
| Gemini | `.query-text`, one `p.query-text-line` per line | The block's lines are collapsed; the user's lines stay | Lines recorded; **unconfirmed live** |
| ChatGPT | `div[dir="auto"]`, one text | Not collapsed: there are no line elements to hide the block alone | One text recorded; **unconfirmed live** |
| Grok | `[data-bubble-text]`, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| claude.ai | `[data-testid="user-message"]`, one `p` per paragraph | The block's paragraphs are collapsed; the user's paragraph stays. Without its line breaks the chip of a results message says "Galamay results" after a reload | Paragraphs recorded; **unconfirmed live** |
| DeepSeek | `.ds-collapsible-text`, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| Mistral Le Chat | The turn's read-only editor, one `p` per line | The block's lines are collapsed; the user's lines stay | Lines recorded; **unconfirmed live** |
| Kimi | `.user-content__text`, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| OpenRouter | The bubble's collapse region, one text | Not collapsed, as ChatGPT | One text recorded; **unconfirmed live** |
| T3 Chat | The message's `.prose`, one paragraph with `<br>` | Not collapsed, as ChatGPT | One paragraph recorded; **unconfirmed live** |

A results message is collapsed whole on every site.

The AI's request blocks are collapsed too: the site's whole code box in a
finished reply (`fold.request`), when its code reads as a request; the prose
stays. The recordings of a finished reply holding a galamay block show each
box, so the selectors are recorded, but the collapsed box was never seen on
a live page.

| Site | Code box collapsed (`fold.request`) | Backed by |
| --- | --- | --- |
| Google AI Studio | `ms-code-block`, with its expansion header | Recorded (finished-galamay); **unconfirmed live** |
| Gemini | `code-block`, with its "Code snippet" header | Recorded (finished-galamay); **unconfirmed live** |
| ChatGPT | `[data-code-block]`, with its header and buttons | Recorded (finished-galamay); **unconfirmed live** |
| Grok | `[data-markdown-code]`, with its label and Copy button | Recorded (finished-galamay); **unconfirmed live** |
| claude.ai | `div[role="group"]:has(pre)`, with its label and Copy button | Recorded (finished-galamay); **unconfirmed live** |
| DeepSeek | `.md-code-block`, with its banner, Copy and Download | Recorded (finished-galamay); **unconfirmed live** |
| Mistral Le Chat | `.markdown-fenced-code-root`, with its header and Copy | Recorded (finished-galamay); **unconfirmed live** |
| Kimi | `.segment-code`, with its label and Copy | Recorded (finished-galamay); **unconfirmed live** |
| OpenRouter | `[class~="group/codeblock"]`, with its header | Recorded (finished-galamay); **unconfirmed live** |
| T3 Chat | The block around the label and `div.shiki`, with Download, wrap and Copy | Recorded (finished-galamay); **unconfirmed live** |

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
nothing in it you care about.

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
    and that the results message shows "Galamay: 1 result, fs.list ok" with
    Show. Press Show and Hide with the mouse and with Tab and Enter; Show
    reveals the message exactly as it was sent. Check the line in the
    site's light and dark theme, and that it is no wider than the message.
    Reload the page: the messages are collapsed again. Check that the reply
    of step 4 shows its prose, and its code box as the line "Galamay
    request: fs.list" with Show, and that the box was shown whole while the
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

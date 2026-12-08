# Chat providers

Galamay works inside AI chat sites through the browser extension. Each site
is described by one data object, a `ProviderSpec`
(`apps/extension/src/providers/`), which the shared adapter reads; what a
spec can say is in the extension's
[README](../apps/extension/README.md#what-a-provider-spec-can-say).

This file says which sites are supported, how far each is tested, what is
known not to work, and how to check a site by hand.

## Supported sites

| Site | Address | In the build since | Level of testing |
| --- | --- | --- | --- |
| Google AI Studio | `https://aistudio.google.com`, chat pages under `/prompts/` (with or without `/u/<n>/`) | phase 2 of provider support | Fixtures and browser tests; site observed by hand on 2026-12-09 |
| Gemini | `https://gemini.google.com`, chat pages under `/app` (with or without `/u/<n>/`) | phase 2 of provider support | Fixtures and browser tests; site observed by hand on 2026-12-09 |

Recorded, not yet in the build: claude.ai, ChatGPT, Grok (next), Mistral Le
Chat, Qwen, Kimi and T3 Chat.

### What "level of testing" means

- **Observed by hand.** On 2026-12-09 each site was used by hand in a
  signed-in browser: four prompts were sent, and the page's structure, its
  timings and how its composer takes text were written down. Galamay itself
  did not run on the live sites that day. Sites change their pages often;
  nothing here says the site still looks the same today.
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

## Terms of service

Each of these sites has terms of use, and they restrict automated access in
different ways. Galamay types into the chat page the user has open and reads
the replies shown there, in the user's own signed-in browser, but it is still
software acting on the page. Whether to use it with a given site is the
user's decision; read that site's terms first.

## Google AI Studio

**Free tier and human review.** Google says that on the free tier of AI
Studio and the Gemini API, human reviewers may read, annotate and process
what is sent and what comes back, to improve its products. Do not send
anything through a free-tier AI Studio chat that you would not want read by a
person: that includes the file names, file contents and results Galamay types
into the chat.

How Galamay works with it, and what backs each point:

| Point | Value | Backed by |
| --- | --- | --- |
| Pages | `/prompts/...`, with or without `/u/<n>/`; elsewhere (library, apps, docs) Galamay reads nothing | Recorded routes |
| Chat id | Temporary chats never get one: the address stays `/prompts/new_chat`. Conversations are told apart by the New chat button and by leaving the page | Recorded |
| Chat id of a saved prompt | `/prompts/<id>`, matched by `^/(?:u/\d+/)?prompts/(?!new_chat)([A-Za-z0-9_-]{10,})` | **Unconfirmed**: saving to Drive was declined during the recording |
| Composer | `ms-prompt-box textarea[formcontrolname="promptText"]`, text set as the textarea's value | Selector recorded; value setting **unconfirmed** (only real typing was recorded; re-recording asked for) |
| Send | Enter is a new line; Galamay clicks Run. A user's Ctrl+Enter is a send | Recorded |
| Stop | The Run button reads "Stop" (with the icon name `progress_activity`) while the model writes | Recorded |
| User and model turns | `ms-chat-turn` with a `.user` or `.model` container; thought turns (`.activity-trace-turn`) are not replies | Recorded |
| End of a reply | The model container gains `has-response-feedback` while the text is still being written out (up to 2.75 s), so the reply ends when Run is back, that marker is there and the text has not changed for 3 s | Recorded timings |
| Code blocks | `ms-code-block[data-test-language]` keeps the tag; the code is `pre > code` exactly | Recorded and checked byte for byte (P1, P2, P4) |
| Line breaks | `<br>` inside a paragraph | Recorded |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced during the recording (re-recording asked for) |
| Drive dialog after the first run | `mat-dialog-container`: reported as needing the user, never clicked | Recorded |
| Paid-tier gate (`ms-payment-gate-view`) | Not used as a message-limit state | **Unconfirmed**: present but hidden in the page, never seen active |
| Signed out, bot check | Not mapped | **Not recorded** (re-recording asked for) |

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
| Chat id | `/app/<16 hex>`, about 3 s after the first send, without a page load | Recorded |
| Composer | Quill editor, `rich-textarea .ql-editor[contenteditable="true"]` (not the `.ql-clipboard` beside it) | Selector recorded |
| How text goes in | One line at a time with a new paragraph between lines, then the browser's text insertion, then a paste of at most 4,000 characters; each is read back and only the exact text counts | **Unconfirmed**: only real typing was recorded. The order follows how Quill handles input; re-recording of each way at 12,000 characters is under way |
| Send and stop | One slot: `.send-button.submit` (label "Send message") exists only while the composer holds text; `.send-button.stop` (label "Stop response") while the model writes | Recorded |
| User text | Read from the visible lines; the hidden label that repeats the text after "You said" is left out | Recorded |
| End of a reply | `message-actions` appears in the reply 0 to 600 ms after Stop goes; the text was final before | Recorded timings |
| Code blocks | `code-block`, code `pre > code` minus the one line break the site always adds | Recorded and checked byte for byte (P1, P2, P4) |
| Language tag | **Lost.** The site shows "Code snippet" for an unknown tag such as `galamay` and keeps it nowhere; Galamay writes such a block as an untagged fence, which the engine accepts when it holds calls. A known tag ("JSON") is read from the label | Recorded |
| Line breaks | Kept as line breaks inside one paragraph | Recorded |
| Lists and inline code | Read as markdown lists and backticks | **Unconfirmed**: not produced during the recording |
| Older turns loaded when scrolling up | Never taken as new messages | **Unconfirmed** on this site: not exercised with four turns |
| Signed out, bot check | Not mapped | **Not recorded** (re-recording asked for) |
| Trusted Types | Galamay writes no HTML into pages on any site | Assumed enforced as on AI Studio; not tested on Gemini |

**A second design.** Gemini is rolling out more than one design of its chat
page. Only one was recorded (the Quill composer above), and only that one is
supported. On another design Galamay does not find its composer or message
list, does nothing, and the side panel says it cannot find them on the page.
A selector that tells the second design apart has been asked for; once it is
recorded, the side panel will name it as a design Galamay does not support.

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
7. Stop a reply with the site's stop control. Check that it is reported as
   not complete.
8. Run a reply again (regenerate or rerun). Check that the side panel says
   the new answer was not used when its turn was already acted on.
9. Start a new chat with the site's own button. Check that the instruction
   block goes in again with the first message.
10. Reload the page while a reply is being written. Check that the reply is
    reported once, when it finishes.
11. On AI Studio: press Enter in the composer (a new line, no send), then
    Ctrl+Enter (a send with the instruction block in front).
12. On Gemini: check that the first message's chat id arrived (the address
    changes to `/app/<id>`) and that the conversation went on in the same
    task.

Write down the date, the browser and its version, and anything that
differed. A difference in the page's structure means the spec needs a new
recording before it is changed.

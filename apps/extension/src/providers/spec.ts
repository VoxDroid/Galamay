/**
 * A provider is data, not code: one object of selectors and a few settings
 * that drive the shared adapter in `src/content/adapter.ts`.
 *
 * Only add a provider whose selectors have been checked against the real
 * site. Unverified selectors are worse than none: they make the adapter send
 * into the wrong element or miss the end of a reply.
 *
 * Every field past the first block is optional, and leaving it out keeps the
 * behaviour the mock chat has always had. Regular expressions are strings so
 * the object stays plain data; one that does not compile counts as absent.
 */
export interface ProviderSpec {
  /** Short stable id sent to the engine in `chat_ready.provider`. */
  id: string;
  /** Name shown to the user. */
  name: string;
  /**
   * Chrome match patterns. They become the content script's `matches` and the
   * manifest's `host_permissions`. Never `<all_urls>` or wildcard hosts.
   */
  matches: string[];
  /** Exact origins the content script and background accept at run time. */
  origins: string[];
  /**
   * Regular expression applied to `pathname`: the pages of the site where
   * Galamay works. Elsewhere on the site (a library, settings, an image
   * tool) the content script reads nothing, sends nothing and reports the
   * page as not a chat. Absent: every page of the origins.
   */
  paths?: string;
  /**
   * Regular expression applied to `pathname + search + hash`. The first
   * capture group is the chat id. No match means a new chat without an id
   * yet. A temporary id that a site shows before the real one (for example
   * `local-...` or a `pa` prefix) must not match: the adapter then sees one
   * conversation that gets its id, not two. Query parameters that change per
   * reply (for example `?rid=`) must stay outside the capture group.
   */
  chatIdPattern?: string;
  /**
   * Other names the site puts at the end of the page title (" - Claude"),
   * besides `name`; they are taken off to read the conversation's title.
   */
  titleNames?: string[];
  /**
   * CSS pixels from the top of the window to the status chip, for a site whose
   * own header would sit under it. Absent: the usual place.
   */
  chipTop?: number;
  composer: ComposerSpec;
  /**
   * How files are attached to a message (protocol section 3, "Attachments"):
   * a recorded way, filled only where a recording shows how the site takes a
   * file and how a taken file looks, tried first; or `generic`. Either way
   * the generic chain (src/content/attach.ts) is tried when the recorded way
   * did not work, so no site is refused before it is tried.
   */
  attach: AttachSpec;
  sendButton: string;
  /** Present and visible while the provider is writing a reply. */
  stopButton: string;
  /**
   * Regular expression on the text of `stopButton`. Set when the site uses
   * one control for both send and stop (it reads "Run" or "Stop"): the
   * control counts as the stop button only while its text matches.
   */
  stopText?: string;
  /**
   * The stop control counts as shown only while the composer is empty: for
   * a site whose one round control is "send" while text waits in the
   * composer and "stop" while a reply is written (the composer is empty
   * then), with no label or text that tells the two apart.
   */
  stopOnlyWhileComposerEmpty?: boolean;
  messageList: string;
  userMessage: string;
  assistantMessage: string;
  /**
   * Attribute on a user or assistant message element that holds the
   * provider's own stable id for that message, when the page has one (for
   * example `data-message-id`). With it, a message is recognised again when
   * the page draws it anew. Without it, messages are told apart by element
   * and position relative to the messages already seen.
   */
  messageId?: string;
  /** Where `messageId` sits when not on the message element itself: a selector inside the message. */
  messageIdFrom?: string;
  /**
   * Regular expression for ids the site gives a message for a moment before
   * its real one (for example ids starting with "assistant"). Such an id
   * counts as no id.
   */
  messageIdTemporary?: string;
  /**
   * Where the exact text of a user message is, when the element shows more
   * (or less) than what was sent: a selector inside the user message; the
   * elements inside it that are one line each (`lines`, which leaves out
   * everything else, such as a hidden label that repeats the text after
   * "You said" in the page's language); elements inside it that are not
   * text (`ignore`: buttons, icons, the header of a code box the page draws
   * in a sent message); and a regular expression removed from the start of
   * that text. While `selector` is not inside the message yet, the message
   * counts as not filled in: it is looked at again once it is, and never
   * read from the rest of the element (which may hold only icon names).
   */
  userText?: {
    selector: string;
    lines?: string;
    ignore?: string;
    strip?: string;
    /** Read as an editor's text: each `<br>` and each paragraph is a line break (for pages that put no line break character after a `<br>`). */
    breaks?: boolean;
  };
  /**
   * What the chip that collapses Galamay's own text in a user message needs
   * (src/content/fold.ts). `body`: the element inside the user message that
   * holds the drawn text; a results message, or a message that is only the
   * instruction block, has this element hidden, and the chip goes just
   * before it. `lines`: a selector, inside `body`, for the elements that are
   * one line (or paragraph) of the drawn text each; only where it is given
   * can the instruction block in front of the user's words be collapsed on
   * its own, and only when the block ends exactly at the end of one of them.
   * `request`: the site's whole code box in a reply (header included), which
   * is collapsed when its code reads as a Galamay request; its code is read
   * as the reply is (`codeBlock`, else a plain `pre`). Without `request`, no
   * reply is collapsed. Without `fold`, nothing is collapsed on the site.
   */
  fold?: { body: string; lines?: string; request?: string };
  /**
   * How a sent message is recognised on the page as the text that was typed.
   * `spacing` (default): the same text once all white space is removed.
   * `letters`: the same letters and digits in the same order, for sites that
   * render a user message as markdown (punctuation such as `*`, `_`, `#` and
   * backticks may vanish). Used only for text Galamay or the user sent from
   * this page a moment ago, never to read anything else.
   */
  ownTextMatch?: 'spacing' | 'letters';
  /**
   * The key that sends from the composer. `enter` (default): Enter without
   * Shift or Alt. `mod-enter`: Ctrl+Enter (Cmd+Enter on a Mac); plain Enter is
   * a new line there and is never treated as a send.
   */
  sendKey?: 'enter' | 'mod-enter';
  /** Inside an assistant message: the element that holds the reply text. Defaults to the message. */
  assistantContent?: string;
  /**
   * Inside an assistant message: the element that holds the text while it is
   * being written, for sites that replace it with a new element (matched by
   * `assistantContent`) once the reply is finished. Used only while
   * `assistantContent` is not there.
   */
  streamingContent?: string;
  /**
   * Appears once the reply is finished (for example the copy button). Looked
   * for on and inside the reply, or inside `replyDoneScope` when set.
   */
  replyDone?: string;
  /** A selector for an ancestor of the reply (the turn wrapper) in which `replyDone` is looked for. */
  replyDoneScope?: string;
  /**
   * `replyDone` alone does not end the reply: the site shows it while the
   * text is still being written out. The reply ends once the marker is there,
   * the stop button is gone, and the text has not changed for `settleMs`.
   */
  settleAfterDone?: boolean;
  /** Anywhere on the page or in the last reply: the reply was cut off or stopped. */
  replyCutOff?: string;
  /** Elements inside a reply that are not part of its text (buttons, toolbars, thinking cards, headers). */
  replyIgnore?: string;
  /** How fenced code blocks are drawn on this site, so they are read back exactly. */
  codeBlock?: CodeBlockRule;
  /** Elements the site draws inline code with when it does not use `code` (for example `span.inline-code`). */
  inlineCode?: string;
  newChatButton?: string;
  /**
   * Attributes whose changes the adapter watches, on top of its own list
   * (hidden, disabled, aria-disabled, class, style, data-state, data-stopped).
   * Needed when a site marks the end of a reply only by an attribute.
   */
  observe?: string[];
  /**
   * Visibility also requires a box with a size: a stop button the site
   * keeps in the page at zero size, or inside a collapsed container, does
   * not count as shown.
   */
  strictVisibility?: boolean;
  /**
   * States of the page. Each is a selector that, when visible, puts the page
   * in that state. Galamay only reports them; it never clicks or answers
   * anything on them.
   */
  states: {
    signedOut?: string;
    captcha?: string;
    messageCap?: string;
    needsUser?: string;
    error?: string;
    /** Regular expression on `pathname + search`: a bot check page (for example `/sorry/`). */
    captchaUrl?: string;
    /** Regular expression on `pathname + search`: a sign-in page of the site. */
    signedOutUrl?: string;
    /**
     * A design of the site Galamay does not support (yet): when visible, the
     * page is reported as one Galamay cannot read, by name, instead of
     * being read with selectors that do not fit it.
     */
    unsupported?: string;
  };
  /**
   * The site's own web search switch while it is on (`selector`, with
   * `text` a case-insensitive regular expression its text must match, for a
   * switch whose label changes). While one is shown the side panel says the
   * AI may mix web content into its reply. Galamay never clicks it.
   */
  webSearchOn?: { selector: string; text?: string };
  /** How to read a reply: convert rendered HTML back to markdown, or take the plain text. */
  extract: 'markdown' | 'text';
  /** Quiet time after the stop button goes away before a reply without `replyDone` counts as finished. */
  settleMs: number;
  /** A reply that changes nothing for this long while unfinished is reported as `needs_user`. */
  stallMs: number;
}

/**
 * One way of putting text into the composer.
 *
 * - `value`: a textarea's value, then an `input` event (React, Angular, Vue
 *   forms follow it).
 * - `execCommand`: the browser's own text insertion. ProseMirror and Tiptap
 *   take it, line breaks included. Lexical loses line breaks with it.
 * - `beforeinput`: an `insertText` input event. Lexical takes it; ProseMirror
 *   ignores it.
 * - `paste`: a paste event with the text as `text/plain`. Many sites turn a
 *   long paste into an attachment, so it is limited by `maxChars` and
 *   `maxBytes` (UTF-8): longer text skips this way.
 * - `lines`: the browser's text insertion one line at a time, with a new
 *   paragraph between lines, for editors that drop line breaks in one
 *   insertion (Quill).
 */
/**
 * How files go into the composer. `via`, tried in order: `input` sets the
 * files on the site's own file input (`input`) and fires `change`; `paste`
 * pastes them into the composer; `drop` drops them on it. A way counts as
 * done when `added` (one element per file the site took) has grown by every
 * file within `waitMs` (default 15 s); `refused` showing means the site
 * turned a file down. When a way fails, what it added is taken out again
 * with `remove` before the next is tried; when none works, nothing is sent.
 * `verified` says whether the way was checked on the live site, or only
 * read from recordings. When it fails without the site refusing a file, the
 * generic chain is tried next.
 */
export type AttachSpec =
  | 'generic'
  | {
      via: Array<'input' | 'paste' | 'drop'>;
      input?: string;
      added: string;
      refused?: string;
      remove?: string;
      waitMs?: number;
      verified: boolean;
    };

export type Insertion =
  | { via: 'value' }
  | { via: 'execCommand' }
  | { via: 'beforeinput' }
  | { via: 'paste'; maxChars?: number; maxBytes?: number }
  | { via: 'lines' };

export interface ComposerSpec {
  selector: string;
  kind: 'textarea' | 'contenteditable';
  /**
   * The ways text is put in, tried in order until the composer reads back
   * exactly the text. Default: `value` for a textarea; `execCommand`, then
   * `beforeinput`, for a rich editor. Never a paste unless listed here.
   */
  insert?: Insertion[];
  /**
   * Shown when the site turned inserted text into an attachment (a pasted
   * text chip, a file card) instead of text. When it appears, the text is
   * not sent.
   */
  attachment?: string;
  /** The control that removes such an attachment again. */
  attachmentRemove?: string;
  /**
   * The most characters the site takes in one message. A text longer than
   * this is refused before anything is typed, with an error that says so.
   */
  maxChars?: number;
}

/**
 * How a site draws a fenced code block. Only what is needed to get the
 * exact text and, where the site keeps it, the language tag. A lost
 * language tag is acceptable; a lost byte of the code is not.
 */
export interface CodeBlockRule {
  /** The element of one code block inside a reply. Its header and buttons are never part of the text. */
  block: string;
  /** Inside the block: the element whose text is the code. Default `pre > code`, else `pre`, else `code`. */
  code?: string;
  /** An attribute that holds the exact code, preferred when present: a selector inside the block (or the block) and the attribute's name. */
  codeAttr?: { selector?: string; name: string };
  /**
   * Inside the block: one element per line, for editors that draw the code
   * themselves (CodeMirror, Monaco). Used when no `code` element is there.
   * Lines are put in order by their `top` style and joined with line
   * breaks; no-break spaces become spaces.
   */
  lines?: string;
  /** Where the language tag is, tried in order. */
  language?: LanguageSource[];
  /** The site's code text always ends with one extra line break: remove it. */
  trimTrailingNewline?: boolean;
}

export type LanguageSource =
  /** An attribute of the block, or of `selector` inside it. */
  | { attr: string; selector?: string; strip?: string }
  /** A class with this prefix on the block, or on `selector` inside it (for example `language-`), with `strip` removed (a site's name for "no tag"). */
  | { classPrefix: string; selector?: string; strip?: string }
  /** The text of an element inside the block (a display label), with `strip` removed. */
  | { text: string; strip?: string };

/** Finds the provider for an origin, or null. */
export function providerForOrigin(providers: readonly ProviderSpec[], origin: string): ProviderSpec | null {
  return providers.find((p) => p.origins.includes(origin)) ?? null;
}

/** A regular expression from a spec string, or null when absent or not valid. */
export function specRegExp(source: string | undefined, flags = ''): RegExp | null {
  if (source === undefined || source === '') return null;
  try {
    return new RegExp(source, flags);
  } catch {
    return null;
  }
}

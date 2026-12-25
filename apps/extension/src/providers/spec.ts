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
   * The address that opens a new chat on the site: an `https` address on one
   * of `origins`, taken from the site's own documented pages (docs/providers.md),
   * never made up. The app lists it on its Sites screen and opens it in the
   * user's browser; it must also match `paths`. Absent: the site is not listed
   * (the mock chat).
   */
  newChatUrl?: string;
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
   * Exact names (case does not matter) the site gives a chat page before the
   * conversation has a title of its own ("New chat", a start page's long
   * name): such a page title is never taken as the conversation's title,
   * with or without the site's name after it.
   */
  noTitle?: string[];
  /**
   * One regular expression (case does not matter, tried from anywhere in the
   * title, so start it with `^`) for the site's own page names that change
   * in their tail (a marketing line after the site's name). A title it
   * matches is no title.
   */
  noTitlePattern?: string;
  /**
   * A regular expression (case does not matter) for what the site puts after
   * a conversation's name in the page's title, where that is more than its
   * name: cut off the end before the title is judged.
   */
  titleTail?: string;
  /**
   * CSS pixels from the top of the window to the status chip, for a site whose
   * own header would sit under it. Absent: the usual place.
   */
  chipTop?: number;
  /** A control of the site that is only sometimes where the chip sits (a button on the start page): while it is shown there, the chip moves just below it. */
  chipBelow?: string;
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
  /** The site asks whether to stop after `stopButton` is pressed: the control that says yes. Pressed once, only right after Galamay's own press for the user's Stop. */
  stopConfirm?: string;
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
  /**
   * A selector of the part of the document that is the page shown now, for a
   * site that keeps other pages alive beside it (hidden, with their messages
   * and message box still in the document). When it matches, every other
   * selector of the spec is looked for inside the first match only; when it
   * matches nothing, the whole document is used, as without it. Looked up
   * again every time: the page shown changes without a page load.
   */
  root?: string;
  messageList: string;
  /**
   * A selector of what the site shows in a chat that has an id but no
   * messages yet (preset cards, a greeting), in place of `messageList`. While
   * it matches a visible element and no message of Galamay's waits to be
   * drawn, a missing message list is no problem, and a reply restored from
   * before a reload is not waited for.
   */
  emptyChat?: string;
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
   * Attribute on a user message element that holds the site's list key for
   * its row, for a site whose list takes older rows out of the page and
   * draws them again as new elements when the user scrolls (a virtual list).
   * An opaque string, only compared: a key seen before means the row is
   * history drawn again, never a new message. It is not an id of the message
   * (see `messageId`): it is never used to find or follow a message, so a
   * key that changes for a reply does no harm. Used for user rows only.
   */
  rowKey?: string;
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
    /**
     * The site draws the user's own text as markdown: code boxes are read
     * back as fenced code with their language, exactly as a reply is read
     * (`readReply` with `extract: 'markdown'`, the spec's `codeBlock` and
     * `inlineCode`, and `ignore` as the elements to leave out). Not used
     * together with `lines`. Markdown may still drop punctuation, so such a
     * site usually also sets `ownTextMatch: 'letters'`.
     */
    markdown?: boolean;
    /**
     * A selector, looked for inside the user message element, for the site's
     * own control that shows the rest of a long message ("Show more"), for a
     * site that keeps only the start of a long message in the page. Pick one
     * that does not depend on the page's language. A match inside the text
     * element (`selector`) never counts. While the control is there, the
     * page's text counts as the text Galamay sent when it is the whole of it
     * or its start of at least `OWN_TEXT_CUT_MIN_CHARS` characters
     * (src/content/adapter.ts). Galamay never clicks it.
     */
    cut?: string;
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
   * this page a moment ago, never to read anything else. The same mode
   * decides how the start of a cut message (`userText.cut`) is compared.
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
  /** The site draws one reply as several `assistantContent` elements (the words in one, a code box in the next): all are read, in page order. */
  assistantContentAll?: boolean;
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
  /**
   * In a background tab the site stops drawing a reply part of the way and
   * still shows it as finished (`replyDone`). A reply that ends while the tab
   * is hidden is then read only once the tab is shown and the text has not
   * changed for `settleMs`.
   */
  drawsOnlyShown?: boolean;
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
    /**
     * Signed out, told by the words of a box that has no mark of its own: it
     * holds when an element matching `selector` is visible and its text
     * matches `pattern` (a regular expression, case does not matter). An
     * element inside a message of the chat never counts.
     */
    signedOutText?: { selector: string; pattern: string };
    captcha?: string;
    messageCap?: string;
    /**
     * The message limit, told by the words of a notice that has no stable
     * attribute: it holds when an element matching `selector` (keep it
     * narrow, for example `p`) is visible and its trimmed text matches
     * `pattern` (a regular expression, case does not matter). An element
     * inside a user or assistant message never counts, so a chat message that
     * quotes the words does not trip it.
     */
    messageCapText?: {
      selector: string;
      pattern: string;
      /** The site writes the notice in the row of the message it refused, under the bubble: only the words of a message are left out, not its whole row. */
      inRow?: boolean;
      /**
       * The notice is a speed limit that passes in a short time (not a quota): when it shows right after a
       * message of Galamay's own, Galamay waits `afterMs` (default 20 000, at most 10 minutes), the wait doubling
       * with each try, and types the same message again, at most `times` times (default 3, at most 5). It does so
       * only when the notice is gone, or when `control` (the site's own retry control) is shown and enabled; it
       * never presses that control (see `neverPress`), it only reads that the site is ready. A reply that came
       * for the first message, or a user message, ends it. After the last try the state is `message_cap`.
       * `whileShown`: the notice stays in the row of the refused message until another message comes (DeepSeek,
       * OpenRouter), so it would never be gone: the message is typed again at the end of each wait although the
       * notice is still shown. Every other end condition holds as without it.
       */
      retry?: { afterMs?: number; times?: number; control?: string; whileShown?: boolean };
    };
    needsUser?: string;
    /**
     * `needsUser` is the site's own permission card (an enabled "Allow"
     * control): the side panel says the site is asking, and Galamay presses
     * nothing in it (see `neverPress`). Only for a card that is gone or
     * disabled once answered, so an answered one is no longer asked about.
     */
    needsUserAsks?: boolean;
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
  /**
   * Which mode of the site this page design is, for a site whose modes are
   * drawn as different page designs (Gemini: Chat and Task). Set on the base
   * spec and on each variant that differs. Only the page side reads it
   * (`PageReading.mode`); it is never sent anywhere.
   */
  mode?: SiteMode;
  /**
   * Where the page shows the name of the chosen model: the element whose
   * text is that name (the picker's label, not its menu). Read only, to show
   * the name with the chat and to say when it changes; Galamay never changes
   * the model. Absent where no saved page shows it.
   */
  model?: string;
  /** The `model` element says more under the name (an effort, a price): the name is its first line of text. */
  modelFirstLine?: boolean;
  /**
   * The site's own switch between its modes, on the start page of a new
   * chat: the buttons that choose each mode (`chat`, `task`), and the
   * attribute that reads "true" on the one chosen now (`pressed`, for
   * example `aria-pressed`). Read for `PageReading.mode` while it is on the
   * page, and pressed by `setMode` only; nothing else presses it.
   */
  modeSwitch?: { chat: string; task: string; pressed: string };
  /** What the page holds only while the chat is in the Task mode, for a chat that shows no switch. Read only. */
  taskMode?: string;
  /**
   * A selector for what Galamay never presses, whatever else it decides: the
   * site's own permission card ("Allow", "Don't allow"). Every press of the
   * adapter goes through one place that refuses anything inside it.
   */
  neverPress?: string;
  /**
   * A card the site shows that asks which of two replies is better, and that
   * has a "Skip" control. Galamay presses that one control by itself, once per
   * card, about 1.5 s after the card is shown, while it is in use in this tab
   * and the user's setting for it is on. `card`: the card; `button`: the
   * controls inside the card that are looked at; `text`: a case-insensitive
   * regular expression that the control's own trimmed text must match in full.
   * Exactly one enabled control must match, else nothing is pressed and the
   * card stays for the user. Nothing else in the card is ever pressed, and the
   * press goes by its own narrow path (`neverPress` still bars the rest of the
   * card). English wording only: in another language no control matches.
   */
  skipCard?: { card: string; button: string; text: string };
  /**
   * Assistant messages inside an element that matches this are not replies
   * for Galamay: not read, not reported, not counted. For a site that keeps a
   * second version of a reply on the page while it is not the one shown.
   */
  assistantIgnoreWithin?: string;
  /**
   * Other designs of the same page, for a site that draws one chat in more
   * than one way. The first variant whose `when` matches a visible element
   * is the page's spec; none matching means the base spec. See `SpecVariant`.
   * The provider stays one provider: its id, name, addresses and title rules
   * are the base's, and the app never sees which design is shown.
   */
  variants?: SpecVariant[];
}

/** The modes a site can offer (see `ProviderSpec.mode`). */
export type SiteMode = 'chat' | 'task';

/**
 * The fields of a spec that describe how a page looks, and so may differ
 * between designs. Everything about who the provider is (id, name, where it
 * runs, the address rules, the title rules) is not here: it cannot change.
 */
export type PageFields = Partial<Omit<ProviderSpec, 'id' | 'name' | 'matches' | 'origins' | 'paths' | 'chatIdPattern' | 'titleNames' | 'noTitle' | 'noTitlePattern' | 'chipTop' | 'chipBelow' | 'variants'>>;

type OptionalKeys<T> = { [K in keyof T]-?: object extends Pick<T, K> ? K : never }[keyof T];

/**
 * One other design of a page. `spec` replaces the base spec's fields of the
 * same name, whole (a variant's `states` is not mixed with the base's);
 * fields it leaves out are the base's. `without` names optional fields of the
 * base that do not apply to this design and are dropped.
 */
export interface SpecVariant {
  /** A short lower-case word, written to the trace when the design is picked. */
  id: string;
  /** A selector: the design is the page's when it matches an element that is shown. */
  when: string;
  spec: PageFields;
  without?: Array<OptionalKeys<PageFields>>;
}

/** The spec to read a page with: the base with the variant's fields laid over it, or the base itself for no variant. */
export function specForVariant(base: ProviderSpec, variant: SpecVariant | null): ProviderSpec {
  if (variant === null) return base;
  const merged: ProviderSpec = { ...base, ...variant.spec };
  // The merged spec is one design: it has no variants of its own.
  Reflect.deleteProperty(merged, 'variants');
  for (const key of variant.without ?? []) Reflect.deleteProperty(merged, key);
  return merged;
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
 * generic chain is tried next. `none`: the site has no way to take a file
 * from Galamay; nothing is tried, a send with files fails at once with the
 * words of `ATTACH_WORDS.notTaken`, and the app is told (`chat_ready.can_attach`).
 */
export type AttachSpec =
  | 'generic'
  | 'none'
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
  /**
   * The site draws a finished block again with a code editor, some time after
   * the reply (Qwen). The editor draws only the lines in view and cuts very
   * long ones, so its lines are never read. Instead the text of the `code`
   * element is kept while the site still has it, and used once it is gone.
   * `editor` matches the block or something in it once it has been drawn
   * again; `writing` while its code is still written. A kept text is whole
   * only when it was read with `writing` gone, or at the end of the reply, and
   * never with `editor` there: the site may put the editor in while the code
   * is still written, beside a `code` element that has only the start of it.
   * With `fromPage` the code of a block with an editor is asked of the page's
   * own data (`src/shared/page-code.ts`), and taken when every line the editor
   * draws (`lines`) is in it. A reply with a block that has no whole text is
   * not passed on; the side panel says so.
   */
  redrawn?: { editor: string; writing: string; lines?: string; fromPage?: boolean };
  /**
   * The `code` element holds one element per line with no line break
   * between them (Duck.ai): each element is a line, and they are joined with
   * line breaks. A line break at the end of an element is not doubled. A
   * `code` element with only text in it is read as it is.
   */
  linePerElement?: boolean;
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

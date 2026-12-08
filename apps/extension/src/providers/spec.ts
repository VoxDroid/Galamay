/**
 * A provider is data, not code: one object of selectors and a few settings
 * that drive the shared adapter in `src/content/adapter.ts`.
 *
 * Only add a provider whose selectors have been checked against the real
 * site. Unverified selectors are worse than none: they make the adapter send
 * into the wrong element or miss the end of a reply.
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
   * Regular expression applied to `pathname + search + hash`. The first
   * capture group is the chat id. No match means a new chat without an id yet.
   */
  chatIdPattern?: string;
  composer: { selector: string; kind: 'textarea' | 'contenteditable' };
  sendButton: string;
  /** Present and visible while the provider is writing a reply. */
  stopButton: string;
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
  /** Inside an assistant message: the element that holds the reply text. Defaults to the message. */
  assistantContent?: string;
  /** Inside an assistant message: appears once the reply is finished (for example the copy button). */
  replyDone?: string;
  /** Anywhere on the page or in the last reply: the reply was cut off or stopped. */
  replyCutOff?: string;
  /** Elements inside a reply that are not part of its text (buttons, toolbars). */
  replyIgnore?: string;
  newChatButton?: string;
  states: {
    signedOut?: string;
    captcha?: string;
    messageCap?: string;
    needsUser?: string;
    error?: string;
  };
  /** How to read a reply: convert rendered HTML back to markdown, or take the plain text. */
  extract: 'markdown' | 'text';
  /** Quiet time after the stop button goes away before a reply without `replyDone` counts as finished. */
  settleMs: number;
  /** A reply that changes nothing for this long while unfinished is reported as `needs_user`. */
  stallMs: number;
}

/** Finds the provider for an origin, or null. */
export function providerForOrigin(providers: readonly ProviderSpec[], origin: string): ProviderSpec | null {
  return providers.find((p) => p.origins.includes(origin)) ?? null;
}

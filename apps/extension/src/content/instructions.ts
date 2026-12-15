/**
 * The instruction block (docs/protocol.md section 5): held per tab, put in
 * front of the user's next message, once per chat.
 *
 * "Once per chat" is tracked by the hash of the block. If the engine sends a
 * different block later (its tool list changed), that new block goes in front
 * of the next message in the same chat; the same block never goes in twice.
 */
import { hashText } from '../shared/hash.ts';
import { INSTRUCTIONS_START } from '../shared/internal.ts';

/** A chat that has no id yet (a new chat before its first message). */
const NEW_CHAT = '\u0000new';

/**
 * Whether the engine's text is an instruction block. Only the engine's own
 * `instructions` text is checked with this (section 3): leading white space
 * is allowed because the block is always typed trimmed and its hash is taken
 * of the trimmed text, so white space around it changes nothing on the page.
 */
export function isInstructionBlock(text: string): boolean {
  return text.trimStart().startsWith(INSTRUCTIONS_START);
}

/**
 * Whether what is in the composer already starts with this exact block, as
 * `composeWithInstructions` writes it (the user sending again after the
 * block was put in). Only then is the block not put in front once more. Text
 * that merely starts with the marker, typed by the user or put in the
 * composer by the page, does not count: the real block still goes in front
 * of it, so a look-alike block can never take the real one's place.
 */
export function startsWithBlock(composerText: string, block: string): boolean {
  const b = block.replace(/\r\n/g, '\n').trim();
  return b !== '' && composerText.replace(/\r\n/g, '\n').trimStart().startsWith(b);
}

/** The text that is sent: the block, a blank line, then what the user typed. */
export function composeWithInstructions(block: string, userText: string): string {
  return `${block.trim()}\n\n${userText}`;
}

/** Removes a leading instruction block from a sent message, if it is there. */
export function stripInstructions(sent: string, block: string | null): string {
  if (block === null) return sent;
  const b = block.trim();
  const s = sent.replace(/\r\n/g, '\n');
  if (s.trimStart().startsWith(b)) return s.trimStart().slice(b.length).replace(/^\s+/, '');
  return sent;
}

/** What stands between an instruction block and the user's folder notes behind it. */
const NOTES_JOIN = '\n\n[galamay notes]\n';

/** The block with the user's folder notes behind it (`notes` starts with `[galamay notes]`). */
export function joinNotes(block: string, notes: string): string {
  return `${block.trimEnd()}\n\n${notes.trim()}`;
}

/** The block without the notes, and the notes (null when it has none). */
export function splitNotes(block: string): { base: string; notes: string | null } {
  const at = block.indexOf(NOTES_JOIN);
  return at < 0 ? { base: block, notes: null } : { base: block.slice(0, at), notes: block.slice(at + 2) };
}

export interface DeliveryRecord {
  chatId: string;
  hash: string;
}

export class InstructionGate {
  private held: string | null = null;
  private heldHash: string | null = null;
  private readonly delivered = new Map<string, string>();

  /** Stores the block from the engine. Returns false if it is not an instruction block. */
  hold(text: string): boolean {
    if (!isInstructionBlock(text)) return false;
    this.held = text;
    // Notes are not part of what is told apart: they go once, with a chat's first block.
    this.heldHash = hashText(splitNotes(text).base.trim());
    return true;
  }

  get heldText(): string | null {
    return this.held;
  }

  /** Restores what the background remembers (survives page reloads). */
  restore(delivered: Record<string, string>): void {
    for (const [chat, hash] of Object.entries(delivered)) {
      if (!this.delivered.has(chat)) this.delivered.set(chat, hash);
    }
  }

  /**
   * The block to put in front of the next message in this chat, or null. The
   * user's folder notes are in it only for a chat that has had no block yet
   * (or after the user asked for the instructions again).
   */
  pending(chatId: string | null): string | null {
    if (this.held === null || this.heldHash === null) return null;
    const had = this.delivered.get(chatId ?? NEW_CHAT);
    if (had === this.heldHash) return null;
    return had === undefined ? this.held : splitNotes(this.held).base;
  }

  /**
   * Records that a block went into this chat: the one given (what was
   * typed, even if the engine sent a newer one meanwhile), or the held one.
   * Returns what to persist.
   */
  markDelivered(chatId: string | null, block: string | null = this.held): DeliveryRecord | null {
    if (block === null) return null;
    const hash = hashText(splitNotes(block).base.trim());
    this.delivered.set(chatId ?? NEW_CHAT, hash);
    return chatId === null ? null : { chatId, hash };
  }

  /**
   * Called when the page's chat id changes. A new chat that got the block and
   * then received its id keeps the block, but only when the caller saw that
   * it is the same conversation (`same`: the message that carried the block is
   * still on the page); any other change starts clean.
   */
  chatChanged(previous: string | null, next: string | null, same = false): DeliveryRecord | null {
    if (previous === next) return null;
    const fresh = this.delivered.get(NEW_CHAT);
    this.delivered.delete(NEW_CHAT);
    if (same && previous === null && next !== null && fresh !== undefined && !this.delivered.has(next)) {
      this.delivered.set(next, fresh);
      return { chatId: next, hash: fresh };
    }
    return null;
  }

  /**
   * The user asked for the instructions again in this chat: the held block
   * goes in front of the next message here once more.
   */
  forget(chatId: string | null): void {
    this.delivered.delete(chatId ?? NEW_CHAT);
  }

  /** The user started a new chat in this tab. */
  newChat(): void {
    this.delivered.delete(NEW_CHAT);
  }
}

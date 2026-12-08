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

export function isInstructionBlock(text: string): boolean {
  return text.trimStart().startsWith(INSTRUCTIONS_START);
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
    this.heldHash = hashText(text.trim());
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

  /** The block to put in front of the next message in this chat, or null. */
  pending(chatId: string | null): string | null {
    if (this.held === null || this.heldHash === null) return null;
    return this.delivered.get(chatId ?? NEW_CHAT) === this.heldHash ? null : this.held;
  }

  /** Records that the held block went into this chat. Returns what to persist. */
  markDelivered(chatId: string | null): DeliveryRecord | null {
    if (this.heldHash === null) return null;
    this.delivered.set(chatId ?? NEW_CHAT, this.heldHash);
    return chatId === null ? null : { chatId, hash: this.heldHash };
  }

  /**
   * Called when the page's chat id changes. A new chat that got the block and
   * then received its id keeps the block; any other change starts clean.
   */
  chatChanged(previous: string | null, next: string | null): DeliveryRecord | null {
    if (previous === next) return null;
    const fresh = this.delivered.get(NEW_CHAT);
    this.delivered.delete(NEW_CHAT);
    if (previous === null && next !== null && fresh !== undefined && !this.delivered.has(next)) {
      this.delivered.set(next, fresh);
      return { chatId: next, hash: fresh };
    }
    return null;
  }

  /** The user started a new chat in this tab. */
  newChat(): void {
    this.delivered.delete(NEW_CHAT);
  }
}

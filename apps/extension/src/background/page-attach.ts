/**
 * The background's side of "Attach a page": a file from the side panel goes to
 * the chat page of one tab, which puts it into the message box and sends
 * nothing, and the answer goes back to the panel that asked. Also here: which
 * of the written-down permissions each open side panel claims.
 */
import type { BgToContent } from '../shared/internal.ts';
import type { ProviderSpec } from '../providers/spec.ts';
import { ATTACH_WORDS } from './attachments.ts';

export interface AttachDeps {
  /** The chat tab, if Galamay sees one there, with its site. */
  tab(tab: number): { live: boolean; provider: Pick<ProviderSpec, 'name' | 'attach'> | undefined } | undefined;
  /** A task of the tab is running or waits for an approval. */
  taskRuns(tab: number): boolean;
  /** A message of Galamay's waits to be typed into the tab, or is being typed. */
  messageWaits(tab: number): boolean;
  send(tab: number, msg: BgToContent): boolean;
  newId(): string;
}

export class PageAttaches {
  private readonly waiting = new Map<string, { tab: number; done: (error: string | null) => void }>();

  constructor(private readonly deps: AttachDeps) {}

  attach(tab: number, name: string, text: string, done: (error: string | null) => void): void {
    const t = this.deps.tab(tab);
    if (!t?.live || !t.provider) return done(ATTACH_WORDS.page);
    if (t.provider.attach === 'none') return done(ATTACH_WORDS.notTaken(t.provider.name, []));
    // The app's setting for attachments is about the AI: the user's own button is not held by it.
    if (this.deps.taskRuns(tab)) return done(ATTACH_WORDS.running);
    if (this.deps.messageWaits(tab)) return done(ATTACH_WORDS.waiting);
    const rid = this.deps.newId();
    this.waiting.set(rid, { tab, done });
    if (!this.deps.send(tab, { k: 'attach', rid, name, text })) {
      this.waiting.delete(rid);
      done(ATTACH_WORDS.page);
    }
  }

  /** The page of `tab` answered. */
  result(tab: number, rid: string, error: string | null): void {
    const w = this.waiting.get(rid);
    if (w === undefined || w.tab !== tab) return;
    this.waiting.delete(rid);
    w.done(error);
  }

  /** The page of `tab` went away. */
  left(tab: number): void {
    for (const [rid, w] of this.waiting) {
      if (w.tab !== tab) continue;
      this.waiting.delete(rid);
      w.done(ATTACH_WORDS.page);
    }
  }
}

/**
 * What the app is told about each chat tab: `chat_ready` when the tab, its
 * state or its conversation is new to the app, and the conversation's title
 * as `chat_ready.title` or `chat_title`. The title goes out only while
 * Galamay is used in the chat, and the app has it, for the chat's current
 * `chat` value, whenever the tab is live and in use: a title read before the
 * chat was in use, or before the chat had its `chat` value, is told when it
 * is (call `announce` again at that moment).
 *
 * `chat_page` tells whether the tab is in the background, the site's mode and
 * the chosen model's name (see `shared/protocol.ts`). The app takes a chat as
 * shown, with no mode and no model, after `chat_ready`, so only a difference
 * from that is sent.
 */
import type { Outgoing, SiteMode } from '../shared/protocol.ts';
import type { TabRecord } from './state.ts';

/** What of a tab record the announcements read. */
export type AnnouncedTab = Pick<TabRecord, 'tab' | 'provider' | 'state' | 'chat' | 'chatId' | 'title' | 'hidden' | 'mode' | 'model'>;

export interface AnnounceDeps {
  /** The link's session generation: a new session knows nothing of what was told before. */
  generation(): number;
  /** Sends a message; the id it was sent with, or null when it could not be sent. */
  send(msg: Outgoing): string | null;
  /** Whether Galamay is used in the chat the tab shows now. */
  active(tab: number): boolean;
  /** The site's name as the extension shows it. */
  providerName(provider: string): string | undefined;
  /** Whether the site has a way for files to be attached; told to the app only when it has none. */
  canAttach?(provider: string): boolean;
}

export class Announcer {
  /** tab -> [session generation, state, chat] last announced to the app. */
  private readonly announced = new Map<number, [number, string, string]>();
  /** tab -> the title the app has for the chat, with the session and chat it was told for. */
  private readonly told = new Map<number, { gen: number; chat: string; title: string }>();

  /** tab -> what the app has of the page (in the background, the site's mode, the model), with the session and chat it was told for. */
  private readonly paged = new Map<number, { gen: number; chat: string; hidden: boolean; mode: SiteMode | undefined; model: string | undefined }>();

  constructor(private readonly deps: AnnounceDeps) {}

  /**
   * Makes sure the app has the tab's chat, state and, while Galamay is used
   * in the chat, its title. Cheap to call again: it sends only what the app
   * does not have yet. For a live tab only.
   */
  announce(t: AnnouncedTab): void {
    const gen = this.deps.generation();
    const prev = this.announced.get(t.tab);
    if (prev && prev[0] === gen && prev[1] === t.state && prev[2] === t.chat) {
      this.title(t, gen);
      this.page(t, gen);
      return;
    }
    const name = this.deps.providerName(t.provider);
    const title = t.title !== undefined && this.deps.active(t.tab) ? t.title : undefined;
    const extra = {
      ...(name !== undefined ? { provider_name: name.slice(0, 64) } : {}),
      ...(title !== undefined ? { title } : {}),
      ...(this.deps.canAttach?.(t.provider) === false ? { can_attach: false } : {}),
      no_id: t.chatId === null,
    };
    if (this.deps.send({ type: 'chat_ready', tab: t.tab, provider: t.provider, chat: t.chat, state: t.state, ...extra }) !== null) {
      this.announced.set(t.tab, [gen, t.state, t.chat]);
      this.told.set(t.tab, { gen, chat: t.chat, title: title ?? '' });
      this.page(t, gen);
    }
  }

  /** The app has the page's visibility, mode and model? Tells it when it does not. */
  private page(t: AnnouncedTab, gen: number): void {
    const was = this.paged.get(t.tab);
    const had = was !== undefined && was.gen === gen && was.chat === t.chat ? was : { hidden: false, mode: undefined, model: undefined };
    const hidden = t.hidden === true;
    const mode = t.mode;
    const model = t.model;
    if (hidden === had.hidden && mode === had.mode && model === had.model) return;
    const msg = { type: 'chat_page' as const, tab: t.tab, chat: t.chat, hidden, ...(mode !== undefined ? { mode } : {}), ...(model !== undefined ? { model } : {}) };
    if (this.deps.send(msg) !== null) this.paged.set(t.tab, { gen, chat: t.chat, hidden, mode, model });
  }

  /** The app has the title the tab's chat has now? Tells it when it does not, and only for a chat in use. */
  private title(t: AnnouncedTab, gen: number): void {
    if (!this.deps.active(t.tab)) return;
    const title = t.title ?? '';
    const was = this.told.get(t.tab);
    const had = was !== undefined && was.gen === gen && was.chat === t.chat ? was.title : '';
    if (title === had) return;
    if (this.deps.send({ type: 'chat_title', tab: t.tab, chat: t.chat, title }) !== null) {
      this.told.set(t.tab, { gen, chat: t.chat, title });
    }
  }

  /** The tab's page is gone: the app is told it closed, and knows nothing more of it. */
  forget(tab: number): void {
    this.announced.delete(tab);
    this.told.delete(tab);
    this.paged.delete(tab);
  }

  /** A new session: the app knows nothing of any tab. */
  clear(): void {
    this.announced.clear();
    this.told.clear();
    this.paged.clear();
  }
}

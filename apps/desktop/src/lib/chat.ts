// How a chat is named wherever a task, an approval, a process or a task list
// is shown: the site's name and the chat's title, "Grok: Fix the importer";
// the site alone when the page showed no title; and the chat's id with its
// tab number, "chat2, tab 2", when the engine knows neither.
//
// The site's name comes from the extension and the title from a web page.
// Both are untrusted: they are only ever text, hidden characters are shown
// as escapes, and a long title is cut, with the whole of it in a tooltip.

import { tr } from '../generated/i18n/tr.ts';
import { graphemes, oneLine, visibleProse } from './text.ts';
import type { ChatInstructions, ChatLabel, HistoryRow, TodoList } from './types.ts';

/** Characters of a chat's title shown before it is cut. */
export const CHAT_TITLE_SHOWN = 60;
/** Characters of a site's name shown before it is cut. */
export const SITE_NAME_SHOWN = 32;

/** A chat's name, in the parts the screen sets apart. */
export interface ChatWords {
  /** The site's name, or its id when it gave no name; null when neither is known. */
  site: string | null;
  /** The chat's title as shown, cut when long; null when the page showed none. */
  title: string | null;
  /** The chat's id and tab, when neither site nor title is known. */
  fallback: string | null;
  /** The name on one line as shown. */
  text: string;
  /** The same with nothing cut, for the tooltip. */
  full: string;
  /** Whether anything was cut. */
  cut: boolean;
}

/** Untrusted text on one line, hidden characters as escapes. */
function clean(s: string | null | undefined): string {
  return oneLine(visibleProse(s ?? ''));
}

function cutTo(s: string, max: number): { text: string; cut: boolean } {
  const g = graphemes(s);
  if (g.length <= max) return { text: s, cut: false };
  return { text: `${g.slice(0, Math.max(1, max - 1)).join('').trimEnd()}\u{2026}`, cut: true };
}

/**
 * The words for a chat. `tab` and `id` are what the engine knew before chats
 * carried a site and a title; they are used only when the label has neither.
 */
export function chatWords(label: ChatLabel | null | undefined, tab: number | null = null, id = '', max = CHAT_TITLE_SHOWN): ChatWords {
  const siteWhole = clean(label?.site_name) || clean(label?.site);
  const titleWhole = clean(label?.title);
  if (siteWhole === '' && titleWhole === '') {
    const chat = clean(label?.chat) || clean(id);
    const fallback = chat
      ? tab === null
        ? chat
        : tr('{chat}, tab {tab}', { chat, tab: String(tab) })
      : tab === null
        ? tr('Chat not recorded')
        : tr('tab {tab}', { tab: String(tab) });
    return { site: null, title: null, fallback, text: fallback, full: fallback, cut: false };
  }
  const site = cutTo(siteWhole, SITE_NAME_SHOWN);
  const title = cutTo(titleWhole, max);
  const join = (s: string, t: string): string => (s && t ? `${s}: ${t}` : s || t);
  return {
    site: siteWhole ? site.text : null,
    title: titleWhole ? title.text : null,
    fallback: null,
    text: join(site.text, title.text),
    full: join(siteWhole, titleWhole),
    cut: site.cut || title.cut,
  };
}

/**
 * The newest request made in a chat, for a chat whose page shows no title:
 * without it two chats of one site read the same. Null when the page gave a
 * title, or nothing was asked there yet. The rows come newest first.
 */
export function lastRequest(rows: readonly HistoryRow[], label: ChatLabel, max = CHAT_TITLE_SHOWN): { text: string; full: string } | null {
  if (label.chat === '' || clean(label.title) !== '') return null;
  for (const r of rows) {
    const full = r.chat?.chat === label.chat ? clean(r.goal) : '';
    if (full !== '') return { text: cutTo(full, max).text, full };
  }
  return null;
}

/** What tells one chat from another: its id, or its tab when the id is not known. */
export function chatKey(label: ChatLabel | null | undefined, tab: number | null = null): string {
  if (label?.chat) return `chat:${label.site ?? ''}:${label.chat}`;
  return tab === null ? 'unknown' : `tab:${String(tab)}`;
}

/** Live tasks under the chat each belongs to, chats in the order of their first task. */
export interface ChatGroup {
  key: string;
  chat: ChatLabel | null;
  tab: number | null;
  rows: HistoryRow[];
}

export function groupByChat(rows: readonly HistoryRow[]): ChatGroup[] {
  const groups: ChatGroup[] = [];
  for (const r of rows) {
    const key = chatKey(r.chat, r.tab ?? null);
    const g = groups.find((x) => x.key === key);
    if (g) g.rows.push(r);
    else groups.push({ key, chat: r.chat ?? null, tab: r.tab ?? null, rows: [r] });
  }
  return groups;
}

/** The AI's task list of a chat, if it wrote one. Lists are kept per chat id; a site, when both name one, must agree. */
export function todoListFor(lists: readonly TodoList[], label: ChatLabel | null | undefined): TodoList | null {
  if (!label?.chat) return null;
  return (
    lists.find((l) => l.chat.chat === label.chat && (!l.chat.site || !label.site || l.chat.site === label.site) && l.items.length > 0) ?? null
  );
}

/** What a chat was given at its start from instruction files and skills, if it was given anything. */
export function instructionUseFor(uses: readonly ChatInstructions[], label: ChatLabel | null | undefined): ChatInstructions | null {
  if (!label?.chat) return null;
  return (
    uses.find(
      (u) =>
        u.chat.chat === label.chat &&
        (!u.chat.site || !label.site || u.chat.site === label.site) &&
        (u.files.length > 0 || u.skipped.length > 0 || u.skills > 0),
    ) ?? null
  );
}

/** The site a history row belongs to, for the filter: its id, else its name, else empty. */
export function siteKey(label: ChatLabel | null | undefined): string {
  return label?.site || clean(label?.site_name) || '';
}

/** The words for a site in the filter. */
export const NO_SITE = tr('Site not recorded');

/** The sites the rows came from, by name, with how many each; rows without a site come last. */
export function sitesIn(rows: readonly HistoryRow[]): { site: string; name: string; count: number }[] {
  const found = new Map<string, { site: string; name: string; count: number }>();
  for (const r of rows) {
    const site = siteKey(r.chat);
    const have = found.get(site);
    if (have) have.count += 1;
    else found.set(site, { site, name: site === '' ? NO_SITE : cutTo(clean(r.chat?.site_name) || site, SITE_NAME_SHOWN).text, count: 1 });
  }
  return [...found.values()].sort((a, b) => (a.site === '' ? 1 : b.site === '' ? -1 : a.name.localeCompare(b.name, 'en')));
}

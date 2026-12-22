/**
 * The sites list the extension tells the app (`sites`), the page's report of
 * its tab and mode (`chat_page`), and the request to press the mode switch
 * (`set_page_mode`, `page_mode_result`): what the extension may send, what it
 * accepts, and that an address that could lead off a site's own origin never
 * passes.
 */
import { describe, expect, it } from 'vitest';
import { Announcer, type AnnouncedTab } from '../../src/background/announce.ts';
import { PROVIDERS as PROD } from '../../src/providers/registry.prod.ts';
import { PROVIDERS as DEV } from '../../src/providers/registry.dev.ts';
import { newChatUrlOk, siteList, siteOriginOk } from '../../src/shared/sites.ts';
import { parseBgToContent, parseContentMessage } from '../../src/shared/internal.ts';
import { validateEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';
import type { Outgoing } from '../../src/shared/protocol.ts';

const env = (type: string, extra: Record<string, unknown> = {}): Record<string, unknown> => ({ v: 3, type, id: 'm1', ...extra });
const entry = { id: 'chatgpt', name: 'ChatGPT', origins: ['https://chatgpt.com'], new_chat_url: 'https://chatgpt.com/' };

describe('every supported site has a new-chat address of its own', () => {
  it('each production spec names one, on its own https origin and on a page of the site where Galamay works', () => {
    expect(PROD.length).toBe(14);
    for (const p of PROD) {
      expect(p.newChatUrl, p.id).toBeDefined();
      const url = new URL(p.newChatUrl ?? '');
      expect(url.protocol, p.id).toBe('https:');
      expect(p.origins, p.id).toContain(url.origin);
      expect(url.username + url.password + url.hash, p.id).toBe('');
      expect(newChatUrlOk(p.newChatUrl ?? '', p.origins), p.id).toBe(true);
      expect(new RegExp(p.paths ?? '').test(url.pathname), `${p.id} paths`).toBe(true);
    }
  });

  it('the list holds the production sites, in order, and leaves out a spec without an address (the mock chat)', () => {
    const list = siteList(PROD);
    expect(list.map((s) => s.id)).toEqual(PROD.map((p) => p.id));
    const dev = siteList(DEV);
    expect(dev.map((s) => s.id)).toEqual(list.map((s) => s.id));
    expect(dev.some((s) => s.id.startsWith('mock'))).toBe(false);
    for (const s of list) {
      expect(validateExtensionMessage(env('sites', { sites: [s] })).ok, s.id).toBe(true);
    }
    expect(validateExtensionMessage(env('sites', { sites: list })).ok).toBe(true);
  });
});

describe('an address that could lead off the site is refused', () => {
  const origins = ['https://chatgpt.com'];
  it('accepts the origin, with or without a plain path', () => {
    for (const ok of ['https://chatgpt.com', 'https://chatgpt.com/', 'https://chatgpt.com/new?a=1&b=2', 'https://chatgpt.com/prompts/new_chat']) expect(newChatUrlOk(ok, origins), ok).toBe(true);
  });
  it('refuses every other host, scheme and character', () => {
    for (const bad of [
      'http://chatgpt.com/',
      'https://chatgpt.com.evil.example/',
      'https://chatgpt.com@evil.example/',
      'https://chatgpt.com:444/',
      'https://evil.example/https://chatgpt.com/',
      'https://chatgpt.com\\evil.example',
      'https://chatgpt.com/ x',
      'https://chatgpt.com/\u0000',
      'https://chatgpt.com/#frag',
      'https://chatgpt.com/<script>',
      ['java', 'script:alert(1)'].join(''),
      'file:///c:/',
      'https://CHATGPT.com/',
      '//chatgpt.com/',
      '',
      `https://chatgpt.com/${'a'.repeat(200)}`,
    ]) {
      expect(newChatUrlOk(bad, origins), bad).toBe(false);
    }
  });
  it('origins are https, lower case and have a dot', () => {
    for (const ok of ['https://chatgpt.com', 'https://www.kimi.ai', 'https://a-b.example.org:8443']) expect(siteOriginOk(ok), ok).toBe(true);
    for (const bad of ['http://chatgpt.com', 'https://chatgpt.com/', 'https://localhost', 'https://Chatgpt.com', 'https://chatgpt.com/path', 'https://-a.com', 'https://a..com', '']) expect(siteOriginOk(bad), bad).toBe(false);
  });
  it('the validator refuses a sites message with such an address, an empty origin list, or too many sites', () => {
    const msg = (e: Record<string, unknown>): boolean => validateExtensionMessage(env('sites', { sites: [{ ...entry, ...e }] })).ok;
    expect(msg({})).toBe(true);
    expect(msg({ new_chat_url: 'https://chatgpt.com.evil.example/' })).toBe(false);
    expect(msg({ new_chat_url: 'http://chatgpt.com/' })).toBe(false);
    expect(msg({ origins: [] })).toBe(false);
    expect(msg({ origins: ['http://chatgpt.com'], new_chat_url: 'http://chatgpt.com/' })).toBe(false);
    expect(msg({ id: 'ChatGPT' })).toBe(false);
    expect(msg({ name: '' })).toBe(false);
    expect(validateExtensionMessage(env('sites', { sites: Array.from({ length: 33 }, () => entry) })).ok).toBe(false);
    expect(validateExtensionMessage(env('sites', { sites: Array.from({ length: 32 }, () => entry) })).ok).toBe(true);
  });
});

describe('chat_page, page_mode_result and set_page_mode on the wire', () => {
  it('chat_page carries the tab, the chat, whether it is hidden and an optional mode', () => {
    expect(validateExtensionMessage(env('chat_page', { tab: 3, chat: 'c1', hidden: true })).ok).toBe(true);
    expect(validateExtensionMessage(env('chat_page', { tab: 3, chat: 'c1', hidden: false, mode: 'task' })).ok).toBe(true);
    expect(validateExtensionMessage(env('chat_page', { tab: 3, chat: 'c1', hidden: false, mode: 'agent' })).ok).toBe(false);
    expect(validateExtensionMessage(env('chat_page', { tab: 3, chat: 'c1' })).ok).toBe(false);
  });
  it('page_mode_result answers one request, with an error of at most 200 characters', () => {
    expect(validateExtensionMessage(env('page_mode_result', { re: 'e1', ok: true, mode: 'chat' })).ok).toBe(true);
    expect(validateExtensionMessage(env('page_mode_result', { re: 'e1', ok: false, error: 'x'.repeat(200) })).ok).toBe(true);
    expect(validateExtensionMessage(env('page_mode_result', { re: 'e1', ok: false, error: 'x'.repeat(201) })).ok).toBe(false);
    expect(validateExtensionMessage(env('page_mode_result', { ok: true })).ok).toBe(false);
  });
  it('set_page_mode is an engine message with a mode and an optional any_chat', () => {
    const ok = validateEngineMessage(env('set_page_mode', { tab: 1, mode: 'task', any_chat: true }));
    expect(ok.ok && ok.value).toMatchObject({ type: 'set_page_mode', tab: 1, mode: 'task', any_chat: true });
    const plain = validateEngineMessage(env('set_page_mode', { tab: 1, mode: 'chat' }));
    expect(plain.ok && plain.value).not.toHaveProperty('any_chat');
    expect(validateEngineMessage(env('set_page_mode', { tab: 1, mode: 'bypass' })).ok).toBe(false);
    expect(validateEngineMessage(env('set_page_mode', { mode: 'chat' })).ok).toBe(false);
  });
  it('a task_state activity keeps a reason it knows and drops one it does not', () => {
    const base = { tab: 1, task: 't1', state: 'running' };
    const known = validateEngineMessage(env('task_state', { ...base, activity: { kind: 'waiting_for_ai', text: 'Waiting.', why: 'tab_hidden' } }));
    expect(known.ok && known.value).toMatchObject({ activity: { kind: 'waiting_for_ai', why: 'tab_hidden' } });
    const unknown = validateEngineMessage(env('task_state', { ...base, activity: { kind: 'waiting_for_ai', text: 'Waiting.', why: 'something_new' } }));
    expect(unknown.ok && unknown.value).toMatchObject({ activity: { kind: 'waiting_for_ai' } });
    expect(unknown.ok && (unknown.value as { activity?: object }).activity).not.toHaveProperty('why');
  });
});

describe('the page and the background pass the page report and the mode request on', () => {
  it('page and mode_result come from the page only in their exact shape', () => {
    const page = (over: Record<string, unknown>): unknown => ({ k: 'page', hidden: false, mode: null, model: null, ...over });
    expect(parseContentMessage(page({ hidden: true }))).toEqual({ k: 'page', hidden: true, mode: null, model: null });
    expect(parseContentMessage(page({ mode: 'task', model: 'Fast' }))).toEqual({ k: 'page', hidden: false, mode: 'task', model: 'Fast' });
    expect(parseContentMessage(page({ hidden: 'yes' }))).toBeNull();
    expect(parseContentMessage(page({ mode: 'agent' }))).toBeNull();
    expect(parseContentMessage(page({ model: 7 }))).toBeNull();
    expect(parseContentMessage(page({ model: 'x'.repeat(1000) }))).toBeNull();
    expect(parseContentMessage({ k: 'mode_result', rid: 'r', result: 'ok', mode: 'chat' })).toEqual({ k: 'mode_result', rid: 'r', result: 'ok', mode: 'chat' });
    expect(parseContentMessage({ k: 'mode_result', rid: 'r', result: 'pressed', mode: 'chat' })).toBeNull();
    expect(parseContentMessage({ k: 'mode_result', rid: '', result: 'ok', mode: null })).toBeNull();
  });
  it('set_mode reaches the page only with a request id, a known mode and an explicit any-chat flag', () => {
    expect(parseBgToContent({ k: 'set_mode', rid: 'r', mode: 'task', anyChat: false })).toEqual({ k: 'set_mode', rid: 'r', mode: 'task', anyChat: false });
    expect(parseBgToContent({ k: 'set_mode', rid: 'r', mode: 'task' })).toBeNull();
    expect(parseBgToContent({ k: 'set_mode', rid: 'r', mode: 'x', anyChat: true })).toBeNull();
    expect(parseBgToContent({ k: 'set_mode', rid: '', mode: 'chat', anyChat: true })).toBeNull();
  });
});

describe('the announcer tells the app only what differs from a chat shown with no mode', () => {
  function make(): { a: Announcer; sent: Outgoing[]; use: { gen: number }; tab: AnnouncedTab } {
    const sent: Outgoing[] = [];
    const use = { gen: 1 };
    const a = new Announcer({
      generation: () => use.gen,
      send: (m) => {
        sent.push(m);
        return `id${String(sent.length)}`;
      },
      active: () => false,
      providerName: () => 'Gemini',
    });
    return { a, sent, use, tab: { tab: 7, provider: 'gemini', state: 'ready', chat: 'sess-1', chatId: null } };
  }
  const pages = (sent: Outgoing[]): unknown[] => sent.filter((m) => m.type === 'chat_page');

  it('a chat shown with no mode costs no chat_page', () => {
    const { a, sent, tab } = make();
    a.announce(tab);
    a.announce({ ...tab, hidden: false });
    expect(sent.map((m) => m.type)).toEqual(['chat_ready']);
  });

  it('tells hidden and the mode when they differ, once each, and again when they change back', () => {
    const { a, sent, tab } = make();
    a.announce(tab);
    a.announce({ ...tab, hidden: true });
    a.announce({ ...tab, hidden: true });
    expect(pages(sent)).toEqual([{ type: 'chat_page', tab: 7, chat: 'sess-1', hidden: true }]);
    a.announce({ ...tab, hidden: true, mode: 'task' });
    a.announce({ ...tab, hidden: false, mode: 'task' });
    a.announce({ ...tab, hidden: false });
    expect(pages(sent)).toEqual([
      { type: 'chat_page', tab: 7, chat: 'sess-1', hidden: true },
      { type: 'chat_page', tab: 7, chat: 'sess-1', hidden: true, mode: 'task' },
      { type: 'chat_page', tab: 7, chat: 'sess-1', hidden: false, mode: 'task' },
      { type: 'chat_page', tab: 7, chat: 'sess-1', hidden: false },
    ]);
  });

  it('the first chat_ready of a hidden tab is followed by its page report, and a new session starts over', () => {
    const { a, sent, use, tab } = make();
    a.announce({ ...tab, hidden: true });
    expect(sent.map((m) => m.type)).toEqual(['chat_ready', 'chat_page']);
    use.gen = 2;
    a.announce({ ...tab, hidden: true });
    expect(sent.map((m) => m.type)).toEqual(['chat_ready', 'chat_page', 'chat_ready', 'chat_page']);
  });

  it('a new conversation in the tab starts from a shown chat with no mode', () => {
    const { a, sent, tab } = make();
    a.announce({ ...tab, hidden: true, mode: 'chat' });
    sent.length = 0;
    a.announce({ ...tab, chat: 'sess-2', hidden: false });
    expect(sent.map((m) => m.type)).toEqual(['chat_ready']);
  });
});

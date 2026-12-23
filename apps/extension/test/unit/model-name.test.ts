// @vitest-environment jsdom
/**
 * The chosen model's name: read from the page where the site's spec says
 * (Mistral's picker, against the recorded page), kept to one short line,
 * counted only once the page has settled, told to the app as
 * `chat_page.model`, and said in the side panel when it changes while a task
 * runs.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Announcer, type AnnouncedTab } from '../../src/background/announce.ts';
import { emptyState, noteModel, type TabRecord } from '../../src/background/state.ts';
import { MODEL_HOLD_MS, MODEL_SETTLE_MS, ModelWatch } from '../../src/content/model.ts';
import { aiStudioProvider } from '../../src/providers/aistudio.ts';
import { claudeAiProvider } from '../../src/providers/claudeai.ts';
import { geminiProvider } from '../../src/providers/gemini.ts';
import { grokProvider } from '../../src/providers/grok.ts';
import { kimiProvider } from '../../src/providers/kimi.ts';
import { mistralProvider } from '../../src/providers/mistral.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { t3ChatProvider } from '../../src/providers/t3chat.ts';
import type { TaskView } from '../../src/shared/internal.ts';
import { cleanModelName } from '../../src/shared/model-name.ts';
import { CHAT_MODEL_CHARS, type Outgoing } from '../../src/shared/protocol.ts';
import { validateEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';
import { $, load, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

describe('cleanModelName', () => {
  it('keeps one trimmed line without control or direction characters, capped', () => {
    expect(cleanModelName('  Think \n\t harder ')).toBe('Think harder');
    expect(cleanModelName('a\u0000b\u202ec\u2066d')).toBe('abcd');
    expect(cleanModelName('<b>x</b>')).toBe('<b>x</b>');
    expect(Array.from(cleanModelName('\u{1D53C}'.repeat(200)))).toHaveLength(CHAT_MODEL_CHARS);
    expect(cleanModelName(' \n ')).toBe('');
  });
});

describe('the adapter reads the name where the spec says', () => {
  it('Mistral: the picker label of the recorded page, and nothing when the picker is gone or hidden', () => {
    load('mistral', 'finished-plain', '/work/11111111-2222-4333-8444-555555555555');
    const { a } = start(mistralProvider);
    expect(a.modelName()).toBe('Fast');
    const picker = $('button[aria-label="Choose model"]');
    picker.setAttribute('hidden', '');
    expect(a.modelName()).toBe('');
    picker.remove();
    expect(a.modelName()).toBe('');
  });

  // The pickers as the start pages drew them on 2026-12-22.
  const pickers: [ProviderSpec, string, string][] = [
    [geminiProvider, '<button data-test-id="bard-mode-menu-button"><span class="mdc-button__label"><div class="logo-pill-label-container"><span class="gds-body-m picker-primary-text">Auto</span><gem-icon class="dropdown-icon"></gem-icon></div></span></button>', 'Auto'],
    [aiStudioProvider, '<ms-model-selector><button class="model-selector-card"><span class="model-card-body"><span class="title">Gemini Hydrogen</span><span class="subtitle">gemini-4-hydrogen</span></span><span class="model-card-chevron">chevron_right</span></button></ms-model-selector>', 'Gemini Hydrogen'],
    [grokProvider, '<button id="model-select-trigger" aria-label="Model: Fast"><span>Fast</span><span><svg></svg></span></button>', 'Fast'],
    [claudeAiProvider, '<button data-testid="model-selector-dropdown"><span class="flex flex-wrap"><span class="truncate">Haiku 5.5</span><span class="shrink-0 whitespace-pre"> Medium</span></span></button>', 'Haiku 5.5'],
    [kimiProvider, '<div class="current-model"><div class="model-name">Instant High</div></div>', 'Instant High'],
    [t3ChatProvider, '<button aria-label="Select model. Current model: Gemini 3.5 Flash-Lite"><div><div>Gemini 3.5 Flash-Lite</div><span><span>$</span><span>.</span></span></div></button>', 'Gemini 3.5 Flash-Lite'],
  ];
  it.each(pickers)('the picker of site %#: the label alone', (spec, html, name) => {
    load('mistral', 'finished-plain', '/work');
    const page = new DOMParser().parseFromString(html, 'text/html');
    document.body.append(...page.body.childNodes);
    const own = { ...mistralProvider, model: spec.model ?? '' };
    expect(start(own).a.modelName()).toBe(name);
  });

  it('is empty for a site whose spec names no place', () => {
    load('mistral', 'finished-plain', '/work');
    const spec = { ...mistralProvider };
    delete spec.model;
    expect(start(spec).a.modelName()).toBe('');
  });
});

describe('ModelWatch', () => {
  it('counts no name of a page still loading, and a name only once it has held', () => {
    const w = new ModelWatch(0);
    expect(w.look('Default', 0)).toBeNull();
    expect(w.look('Default', MODEL_HOLD_MS)).toBeNull();
    expect(w.look('Mine', 2000)).toBeNull();
    expect(w.look('Mine', MODEL_SETTLE_MS - 1)).toBeNull();
    expect(w.look('Mine', MODEL_SETTLE_MS)).toBe('Mine');
    // Another name: the old one stands until the new one has held.
    expect(w.look('Other', 10_000)).toBe('Mine');
    expect(w.look('Other', 10_000 + MODEL_HOLD_MS)).toBe('Other');
  });

  it('keeps the last name while the page shows none, and starts over for another conversation', () => {
    const w = new ModelWatch(0);
    w.look('A', MODEL_SETTLE_MS);
    expect(w.look('A', MODEL_SETTLE_MS + MODEL_HOLD_MS)).toBe('A');
    expect(w.look('', 20_000)).toBe('A');
    w.reset(30_000);
    expect(w.look('B', 30_000)).toBeNull();
    expect(w.look('B', 30_000 + MODEL_SETTLE_MS)).toBe('B');
  });
});

const task = (over: Partial<TaskView>): TaskView => ({ task: 't1', tab: 7, state: 'running', reason: null, cards: [], approval: null, undo: null, error: null, updatedAt: 0, session: 'S', ...over });

describe('the side panel notice', () => {
  const record = (): TabRecord => ({ tab: 7, provider: 'mistral', state: 'ready', chatId: null, session: 's', chat: 'c', live: true, instructions: null, delivered: {}, expect: null, reported: {} });

  it('says a change while a task of the tab runs, and nothing for the first name or an empty one', () => {
    const s = emptyState();
    s.tasks['t1'] = task({});
    const t = record();
    noteModel(s, t, 'Fast', 1);
    noteModel(s, t, '', 2);
    expect(s.notices).toEqual([]);
    expect(t.model).toBe('Fast');
    noteModel(s, t, 'Think', 3);
    expect(s.notices.map((n) => [n.tab, n.kind, n.text])).toEqual([[7, 'model', 'The model changed from Fast to Think.']]);
  });

  it('says nothing when no task of the tab runs', () => {
    const s = emptyState();
    s.tasks['t1'] = task({ state: 'done' });
    s.tasks['t2'] = task({ task: 't2', tab: 8 });
    const t = record();
    noteModel(s, t, 'Fast', 1);
    noteModel(s, t, 'Think', 2);
    expect(t.model).toBe('Think');
    expect(s.notices).toEqual([]);
  });
});

describe('chat_page.model', () => {
  function make(): { a: Announcer; sent: Outgoing[]; tab: AnnouncedTab } {
    const sent: Outgoing[] = [];
    const a = new Announcer({
      generation: () => 1,
      send: (m) => {
        sent.push(m);
        return `id${String(sent.length)}`;
      },
      active: () => false,
      providerName: () => 'Mistral Le Chat',
    });
    return { a, sent, tab: { tab: 7, provider: 'mistral', state: 'ready', chat: 'sess-1', chatId: null } };
  }

  it('is told once, again when it changes, and left out when the page shows none', () => {
    const { a, sent, tab } = make();
    a.announce(tab);
    a.announce({ ...tab, model: 'Fast' });
    a.announce({ ...tab, model: 'Fast' });
    a.announce({ ...tab, model: 'Think' });
    expect(sent.filter((m) => m.type === 'chat_page')).toEqual([
      { type: 'chat_page', tab: 7, chat: 'sess-1', hidden: false, model: 'Fast' },
      { type: 'chat_page', tab: 7, chat: 'sess-1', hidden: false, model: 'Think' },
    ]);
  });

  it('is within the wire limit', () => {
    const msg = (model: unknown): unknown => ({ v: 3, id: 'x1', type: 'chat_page', tab: 7, chat: 'sess-1', hidden: false, model });
    expect(validateExtensionMessage(msg('x'.repeat(CHAT_MODEL_CHARS))).ok).toBe(true);
    expect(validateExtensionMessage(msg('x'.repeat(CHAT_MODEL_CHARS + 1))).ok).toBe(false);
    expect(validateExtensionMessage(msg('')).ok).toBe(false);
    expect(validateEngineMessage(msg('x')).ok).toBe(false);
  });
});

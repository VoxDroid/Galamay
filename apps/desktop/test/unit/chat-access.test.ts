// What the AI may do in each chat (ChatAccessBlock): every control sends what
// was chosen, shows what the engine then holds, and says when it was refused.
import { describe, expect, it, type Mock } from 'vitest';
import ChatAccessBlock from '../../src/screens/ChatAccessBlock.svelte';
import type { AppState } from '../../src/lib/state.svelte.ts';
import type { ChatAccess, Role, Unattended } from '../../src/lib/types.ts';
import { AWAY_WORDS, PROGRAM_ACCESS_WORDS, UPDATE_EXTENSION } from '../../src/lib/text.ts';
import { allByTestId, buttonByText, byTestId, chatLabel, click, render, settle, snapshot, started, type FakeBackend } from './helpers.ts';

const ID = 'chat1';

const chat = (over: Partial<ChatAccess> = {}): ChatAccess => ({
  chat: chatLabel(),
  access: 'read_write',
  own: true,
  plan: false,
  open: true,
  ...over,
});

const state = (over: Partial<Unattended> = {}): Unattended => ({
  schedules: [],
  away: [],
  told: false,
  update_extension: false,
  helpers: [],
  takes_told: false,
  ...over,
});

const role = (name: string): Role => ({ name, words: '', access: 'full', off: [] });

async function home(
  chats: ChatAccess[],
  prepare: (b: FakeBackend) => void = () => undefined,
): Promise<{ app: AppState; backend: FakeBackend; target: HTMLElement }> {
  const { app, backend } = await started(snapshot({ chat_access: chats }));
  prepare(backend);
  const { target } = render(ChatAccessBlock, { app });
  await settle();
  return { app, backend, target };
}

const box = (root: ParentNode, id: string): HTMLInputElement => byTestId<HTMLInputElement>(root, id);
const select = (root: ParentNode, id: string): HTMLSelectElement => byTestId<HTMLSelectElement>(root, id);
const absent = (root: ParentNode, id: string): boolean => root.querySelector(`[data-testid="${id}"]`) === null;

function choose(el: HTMLSelectElement, value: string): void {
  el.value = value;
  el.dispatchEvent(new Event('change', { bubbles: true }));
}

interface Control {
  what: string;
  sends: keyof FakeBackend;
  args: unknown[];
  act: (target: HTMLElement) => void;
  /** What the control shows when nothing was saved. */
  before: (target: HTMLElement) => unknown;
}

const CONTROLS: Control[] = [
  {
    what: 'the level',
    sends: 'setChatAccess',
    args: [ID, 'full'],
    act: (t) => choose(select(t, 'chat-level'), 'full'),
    before: (t) => select(t, 'chat-level').value,
  },
  {
    what: 'the role',
    sends: 'setChatRole',
    args: [ID, 'Reviewer'],
    act: (t) => choose(select(t, 'chat-role'), 'Reviewer'),
    before: (t) => select(t, 'chat-role').value,
  },
  {
    what: 'plan mode',
    sends: 'setPlanMode',
    args: [ID, true],
    act: (t) => click(box(t, 'chat-plan')),
    before: (t) => box(t, 'chat-plan').checked,
  },
  {
    what: 'a group of tools',
    sends: 'setChatTools',
    args: [ID, 'web', false],
    act: (t) => click(box(t, 'chat-tools-web')),
    before: (t) => box(t, 'chat-tools-web').checked,
  },
  {
    what: 'the messages while away',
    sends: 'setAwayUpdates',
    args: [ID, true],
    act: (t) => click(box(t, 'chat-away')),
    before: (t) => box(t, 'chat-away').checked,
  },
  {
    what: 'asking other chats',
    sends: 'setMayAsk',
    args: [ID, true],
    act: (t) => click(box(t, 'chat-may-ask')),
    before: (t) => box(t, 'chat-may-ask').checked,
  },
  {
    what: 'taking work',
    sends: 'setTakesWork',
    args: [ID, true],
    act: (t) => click(box(t, 'chat-takes-work')),
    before: (t) => box(t, 'chat-takes-work').checked,
  },
];

describe('A chat on Home', () => {
  it.each(CONTROLS)('shows $what as before when the app refuses it, and says why', async ({ sends, args, act, before }) => {
    const { backend, target } = await home([chat()], (b) => {
      b.roles.mockResolvedValue([role('Reviewer')]);
      b.unattended.mockResolvedValue(state());
    });
    const was = before(target);
    (backend[sends] as Mock).mockRejectedValueOnce({ code: 'refused', message: 'That chat is gone.' });
    act(target);
    await settle();
    expect(backend[sends]).toHaveBeenCalledWith(...args);
    expect(before(target)).toBe(was);
    const error = byTestId(target, 'chat-access-error');
    expect(error.textContent).toContain('That chat is gone.');
    click(buttonByText(error, 'Dismiss'));
    expect(absent(target, 'chat-access-error')).toBe(true);
  });

  it('shows what the engine holds once each choice is saved', async () => {
    const { backend, target } = await home([chat()], (b) => {
      b.roles.mockResolvedValue([role('Reviewer')]);
      b.unattended.mockResolvedValue(state({ takes_told: true }));
    });
    const holds = (over: Partial<ChatAccess>): void => {
      backend.chatAccess.mockResolvedValue([chat(over)]);
    };

    holds({ access: 'full' });
    choose(select(target, 'chat-level'), 'full');
    await settle();
    expect(select(target, 'chat-level').value).toBe('full');

    holds({ access: 'full', role: 'Reviewer' });
    choose(select(target, 'chat-role'), 'Reviewer');
    await settle();
    expect(select(target, 'chat-role').value).toBe('Reviewer');

    // Choosing "no role" sends none, not an empty name.
    holds({ access: 'full', role: null });
    choose(select(target, 'chat-role'), '');
    await settle();
    expect(backend.setChatRole).toHaveBeenLastCalledWith(ID, null);
    expect(select(target, 'chat-role').value).toBe('');

    holds({ plan: true });
    click(box(target, 'chat-plan'));
    await settle();
    expect(box(target, 'chat-plan').checked).toBe(true);
    expect(byTestId(target, 'chat-access-note').textContent).toContain('Only tools that read run');

    holds({ off: ['web'] });
    click(box(target, 'chat-tools-web'));
    await settle();
    expect(box(target, 'chat-tools-web').checked).toBe(false);
    expect(byTestId(target, 'chat-tools-line').textContent).toBe('Tools off: Web');

    expect(absent(target, 'chat-access-error')).toBe(true);
  });

  it('leaves without an error when the chat closed while a choice was saved', async () => {
    for (const { sends, args, act } of CONTROLS.slice(0, 4)) {
      const { backend, target } = await home([chat()], (b) => {
        b.roles.mockResolvedValue([role('Reviewer')]);
        b.unattended.mockResolvedValue(state());
      });
      backend.chatAccess.mockResolvedValue([]);
      act(target);
      await settle();
      expect(backend[sends]).toHaveBeenCalledWith(...args);
      expect(absent(target, 'chat-access-row')).toBe(true);
      expect(absent(target, 'chat-access-error')).toBe(true);
      document.body.replaceChildren();
    }
  });

  it('keeps the switches between chats off until the engine says they are on', async () => {
    // The app answers yes but lists nothing: the box must not stay ticked.
    const { backend, target } = await home([chat()], (b) => b.unattended.mockResolvedValue(state({ takes_told: true })));
    for (const [id, sends] of [
      ['chat-away', 'setAwayUpdates'],
      ['chat-may-ask', 'setMayAsk'],
      ['chat-takes-work', 'setTakesWork'],
    ] as const) {
      click(box(target, id));
      await settle();
      expect(backend[sends]).toHaveBeenCalledWith(ID, true);
      expect(box(target, id).checked).toBe(false);
    }
  });

  it('keeps those switches disabled until what they stand for is known', async () => {
    const { target } = await home([chat()], (b) => b.unattended.mockRejectedValue({ code: 'engine_down', message: 'No.' }));
    for (const id of ['chat-away', 'chat-may-ask', 'chat-takes-work']) expect(box(target, id).disabled).toBe(true);
    expect(select(target, 'chat-level').disabled).toBe(false);
  });

  it('cannot change a chat the engine does not know', async () => {
    const { target } = await home([chat({ chat: chatLabel({ chat: '' }) })], (b) => {
      b.roles.mockResolvedValue([role('Reviewer')]);
      b.unattended.mockResolvedValue(state());
    });
    for (const id of ['chat-level', 'chat-role', 'chat-plan', 'chat-away', 'chat-may-ask', 'chat-takes-work']) {
      expect(byTestId<HTMLInputElement>(target, id).disabled).toBe(true);
    }
    expect(byTestId(target, 'chat-tools').querySelector('fieldset')?.disabled).toBe(true);
  });

  it('keeps a role that was renamed or deleted since in the list, chosen', async () => {
    const { target } = await home([chat({ role: 'Old name' })], (b) => b.roles.mockResolvedValue([role('Reviewer')]));
    const pick = select(target, 'chat-role');
    expect([...pick.options].map((o) => o.value)).toEqual(['', 'Old name', 'Reviewer']);
    expect(pick.value).toBe('Old name');
  });

  it('offers no role where there is none to give', async () => {
    const { target } = await home([chat()]);
    expect(absent(target, 'chat-role')).toBe(true);
  });

  it('says what holds for the messages while away', async () => {
    const away = (resting: boolean) => [{ chat: ID, resting }];
    for (const [over, words] of [
      [{ away: away(false) }, AWAY_WORDS.on],
      [{ away: away(true) }, AWAY_WORDS.resting],
      [{ away: away(false), update_extension: true }, UPDATE_EXTENSION],
    ] as const) {
      const { target } = await home([chat()], (b) => b.unattended.mockResolvedValue(state(over)));
      expect(box(target, 'chat-away').checked).toBe(true);
      expect(byTestId(target, 'chat-away-note').textContent).toBe(words);
      document.body.replaceChildren();
    }
  });

  it('says once where work from another chat goes, until that is closed', async () => {
    const { backend, target } = await home([chat()], (b) => b.unattended.mockResolvedValue(state()));
    backend.unattended.mockResolvedValue(state({ takes_told: true, helpers: [{ chat: ID, name: 'chat-1', may_ask: false, takes: true }] }));
    click(box(target, 'chat-takes-work'));
    await settle();
    click(buttonByText(byTestId(target, 'chat-takes-told'), 'Dismiss'));
    expect(absent(target, 'chat-takes-told')).toBe(true);
  });

  it('says whose level a chat or a connected program has', async () => {
    const program = (id: string, own: boolean): ChatAccess => chat({ chat: chatLabel({ chat: id, site: 'program', site_name: 'Editor' }), own });
    const { target } = await home([program('p1', true), program('p2', false), chat(), chat({ chat: chatLabel({ chat: 'c2' }), own: false })]);
    const notes = allByTestId(target, 'chat-access-note').map((n) => n.textContent.trim());
    // Only a program says whose level it has; a chat at the full level says nothing about it.
    expect(notes).toEqual([PROGRAM_ACCESS_WORDS.own, PROGRAM_ACCESS_WORDS.starts]);
    // A program has no plan mode, no role and no switches between chats.
    const first = allByTestId(target, 'chat-access-row')[0] as HTMLElement;
    for (const id of ['chat-plan', 'chat-role', 'chat-away', 'chat-may-ask', 'chat-takes-work']) expect(absent(first, id)).toBe(true);
  });
});

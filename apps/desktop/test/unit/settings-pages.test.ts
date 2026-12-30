// Settings: six rows and nothing else; the pages General, Permissions and
// Advanced with what each holds and how a closed group says what was changed;
// the Browser page; and Help.
import { flushSync } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import SettingsScreen from '../../src/screens/SettingsScreen.svelte';
import PairingScreen from '../../src/screens/PairingScreen.svelte';
import HelpScreen from '../../src/screens/HelpScreen.svelte';
import type { Screen } from '../../src/lib/state.svelte.ts';
import type { Snapshot, StatusView } from '../../src/lib/types.ts';
import { ENDPOINT, allByTestId, approval, buttonByText, byTestId, chatLabel, click, preview, processSettings, render, settle, snapshot, started, status, toolServerView, type FakeBackend } from './helpers.ts';

const words = (el: Element): string => el.textContent.replace(/\s+/g, ' ').trim();
const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

async function settings(part: Screen, over: Partial<Snapshot> = {}, before: (b: FakeBackend) => void = () => {}) {
  const s = await started(snapshot(over));
  before(s.backend);
  const go = vi.fn<(to: Screen) => void>();
  const shown = render(SettingsScreen, { app: s.app, go, part });
  await settle();
  return { ...s, ...shown, go };
}

describe('The Settings page', () => {
  it('holds six rows and nothing else, each leading to its page', async () => {
    const { target, go } = await settings('settings');
    const rows = [...target.querySelectorAll<HTMLButtonElement>('button')];
    expect(rows.map((r) => r.querySelector('.strong')?.textContent)).toEqual(['General', 'Browser', 'Permissions', 'Advanced', 'Help', 'About']);
    expect(target.querySelector('input, select, fieldset')).toBeNull();
    for (const r of rows) click(r);
    expect(go.mock.calls.map(([to]) => to)).toEqual(['general', 'pairing', 'privacy', 'developers', 'help', 'about']);
  });

  it('works where nothing listens to a row', async () => {
    const { app } = await started();
    const { target } = render(SettingsScreen, { app, part: 'settings' });
    click(byTestId(target, 'tab-general'));
    expect(app.screen).toBe('status');
  });

  it.each([
    ['general', 'General', ['look', 'start-at-login', 'start-in-tray', 'close-window-tray', 'close-window-quit', 'close-window-ask', 'notify-when-hidden'], ['mode-choices', 'fold-programs']],
    ['privacy', 'Permissions', ['mode-choices', 'always-asks', 'default-access', 'mask-secrets', 'pause-on-model-change', 'web-settings', 'web-read-hosts', 'web-write-hosts', 'command-rules'], ['fold-programs', 'extra-tools-settings', 'site-sizes']],
    ['developers', 'Advanced', ['fold-programs', 'fold-results', 'fold-instructions', 'fold-programs-server', 'fold-control'], ['mode-choices', 'extra-tools-settings', 'web-settings']],
  ] as const)('%s holds what belongs to it', async (part, title, has, not) => {
    const { target } = await settings(part);
    expect(target.querySelector('h1')?.textContent).toBe(title);
    for (const id of has) expect(target.querySelector(`[data-testid="${id}"]`), id).not.toBeNull();
    for (const id of not) expect(target.querySelector(`[data-testid="${id}"]`), id).toBeNull();
  });
});

describe('General', () => {
  it('says what the chosen movement does, and follows the choice', async () => {
    const { target, app } = await settings('general');
    expect(words(byTestId(target, 'movement-detail'))).toBe('The arm brings you questions and takes your answers away.');
    await press(byTestId(target, 'look-style-simple'));
    expect(app.look.style).toBe('simple');
    expect(words(byTestId(target, 'movement-detail'))).toBe('No arm and no movement. Just the words and the buttons.');
  });
});

describe('Permissions', () => {
  it('says the four modes in one line each, what always asks, and keeps the exact rules closed', async () => {
    const { target } = await settings('privacy');
    expect(allByTestId(target, 'mode-manual')).toHaveLength(1);
    expect(byTestId<HTMLDetailsElement>(target, 'mode-rules').open).toBe(false);
    const always = words(byTestId(target, 'always-asks'));
    expect(always).toContain('the clipboard');
    expect(always).toContain('This catches the plain cases, not every one.');
    expect(always).toContain('Blocked places stay blocked.');
  });

  it('says that the browser changed the mode', async () => {
    const { target, backend } = await settings('privacy', { status: status({ mode: 'auto' }) });
    expect(absent(target, 'settings-mode-note')).toBe(true);
    backend.emit({ kind: 'engine', event: { event: 'mode_changed', mode: 'manual', previous: 'auto', by: 'extension' } });
    flushSync();
    expect(words(byTestId(target, 'settings-mode-note'))).toBe('The browser extension changed the approval mode to Manual.');
  });

  it('raises at once while nothing waits, Bypass included', async () => {
    const { target, backend } = await settings('privacy');
    await press(byTestId(target, 'mode-bypass'));
    expect(absent(target, 'mode-confirm')).toBe(true);
    expect(backend.setMode).toHaveBeenCalledWith('bypass');
  });

  it('asks before a raise that lets a waiting change run', async () => {
    const { target, backend } = await settings('privacy', { approvals: [approval('t1', [preview()])] });
    backend.modeWouldRun.mockResolvedValue(1);
    await press(byTestId(target, 'mode-bypass'));
    expect(absent(target, 'mode-confirm')).toBe(false);
    expect(backend.setMode).not.toHaveBeenCalled();
  });

  it('sets the mode at once where no waiting change would run', async () => {
    const { target, backend } = await settings('privacy', { approvals: [approval('t1', [preview()])] });
    await press(byTestId(target, 'mode-accept_edits'));
    expect(absent(target, 'mode-confirm')).toBe(true);
    expect(backend.setMode).toHaveBeenCalledWith('accept_edits');
  });

  it('says why a new default access was not kept, until the line is put away', async () => {
    const { target, backend } = await settings('privacy');
    backend.setDefaultAccess.mockRejectedValueOnce({ code: 'failed', message: 'Not saved.' });
    const select = byTestId<HTMLSelectElement>(target, 'default-access');
    select.value = 'read_only';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();
    expect(words(byTestId(target, 'access-error'))).toContain('Not saved.');
    await press(buttonByText(byTestId(target, 'access-error'), 'Dismiss'));
    expect(absent(target, 'access-error')).toBe(true);
  });

  it('names your own SearXNG beside the closed search choice only while it is the one in use', async () => {
    const usual = await settings('privacy');
    expect(words(byTestId(usual.target, 'web-search').querySelector('summary') as Element)).toBe('Where the AI searches');
    const own = await settings('privacy', {}, (b) => b.webSettings.mockResolvedValue({ enabled: true, allow_local: false, read_hosts: [], write_hosts: [], search_source: 'searxng', searxng_url: 'https://s.example.org' }));
    await own.app.loadWebSettings();
    await settle();
    expect(words(byTestId(own.target, 'web-search').querySelector('summary') as Element)).toBe('Where the AI searches Your own SearXNG instance');
  });
});

describe('The closed groups of Permissions', () => {
  const FOLDS = ['mode-rules', 'fold-new-chats', 'fold-safety', 'fold-web', 'fold-rules'];

  it('say nothing while all is as shipped', async () => {
    const { target } = await settings('privacy');
    for (const f of FOLDS) {
      expect(byTestId<HTMLDetailsElement>(target, f).open, f).toBe(false);
      expect(absent(target, `${f}-changed`), f).toBe(true);
    }
  });

  it('say what is not', async () => {
    const { target } = await settings(
      'privacy',
      {
        status: status({ default_access: 'read_only' }),
        safety_settings: { mask_secrets: false, notes_in_new_chats: true, pause_on_model_change: true },
        command_rules: [{ id: 'r1', program: 'git', scope: 'exact', args: ['status'] }],
      },
      (b) => b.webSettings.mockResolvedValue({ enabled: false, allow_local: true, read_hosts: ['docs.rs'], write_hosts: [], search_source: 'searxng', searxng_url: 'https://search.example.org' }),
    );
    expect(FOLDS.slice(1).map((f) => words(byTestId(target, `${f}-changed`)))).toEqual([
      'Read only',
      'Secrets are not masked, Pause the task when the model changes',
      'Off, This computer and your network allowed, Hosts listed, Your own SearXNG instance',
      '1 rule',
    ]);
  });
});

describe('Advanced', () => {
  const FOLDS = ['fold-programs', 'fold-results', 'fold-instructions', 'fold-programs-server', 'fold-control'];
  const changed = (t: ParentNode, fold: string): string => words(byTestId(t, `${fold}-changed`));

  it('keeps every group closed and says nothing beside one that is as shipped', async () => {
    const { target } = await settings('developers');
    for (const f of FOLDS) {
      expect(byTestId<HTMLDetailsElement>(target, f).open, f).toBe(false);
      expect(absent(target, `${f}-changed`), f).toBe(true);
    }
  });

  it('says in a closed group what is not as shipped', async () => {
    const size = { site: 'grok', name: 'Grok', result_chars: 9000, default_chars: 32000, min_chars: 4000, max_chars: 32000, changed: true };
    const { target } = await settings(
      'developers',
      {
        process_settings: processSettings({ on_quit: 'leave_running', max_wait_secs: 900, log_retention: 'forever', local_time: 'off' }),
        attachment_settings: { long_results_as_file: true, ai_attachments: false },
        site_sizes: [size],
        workstyle_settings: { project_instructions: false, disabled_skills: [] },
        safety_settings: { mask_secrets: true, notes_in_new_chats: false, pause_on_model_change: false },
        tool_server: toolServerView({ enabled: true, url: 'http://127.0.0.1:1/mcp', programs: [{ id: 'program:1', chat: chatLabel(), connected_at: 1, last_used_at: 2, task: null }] }),
        control: { enabled: true, allow_send: true, allow_mode_switch: false, endpoint: ENDPOINT },
      },
      (b) => b.userInstructions.mockResolvedValue('Answer in English.'),
    );
    expect(changed(target, 'fold-programs')).toBe('Left running after quit, Longest wait 900 s, Logs kept until cleared, Local time not told');
    expect(changed(target, 'fold-results')).toBe('Long results as a file, The AI cannot attach files, 1 site with its own size');
    expect(changed(target, 'fold-instructions')).toBe('Instruction files off, Folder notes not sent, Your own instructions');
    expect(changed(target, 'fold-programs-server')).toBe('On, 1 program connected');
    expect(changed(target, 'fold-control')).toBe('On, May write into chats, Cannot switch Gemini');
  });

  it('says that the tool server is on but does not run', async () => {
    const { target } = await settings('developers', { tool_server: toolServerView({ enabled: true, problem: 'The port is taken.' }) });
    expect(changed(target, 'fold-programs-server')).toBe('Not running');
  });

  it('says nothing of programs that may use Galamay while the engine is not running', async () => {
    const { target } = await settings('developers', { tool_server: null });
    expect(absent(target, 'fold-programs-server-changed')).toBe(true);
  });

  it('says why the choice about folder notes was not kept, until the line is put away', async () => {
    const { target, backend } = await settings('developers');
    backend.setSafetySettings.mockRejectedValueOnce({ code: 'failed', message: 'Not saved.' });
    await press(byTestId(target, 'notes-in-new-chats'));
    await press(buttonByText(byTestId(target, 'notes-error'), 'Dismiss'));
    expect(absent(target, 'notes-error')).toBe(true);
  });

  it('follows your own instructions as they are saved and emptied', async () => {
    const { target } = await settings('developers');
    const area = byTestId<HTMLTextAreaElement>(target, 'user-instructions-text');
    for (const [text, shown] of [['Be brief.', true], ['   ', false]] as const) {
      area.value = text;
      area.dispatchEvent(new Event('input', { bubbles: true }));
      flushSync();
      await press(byTestId(target, 'user-instructions-save'));
      expect(absent(target, 'fold-instructions-changed')).toBe(!shown);
    }
  });
});

describe('The Browser page', () => {
  const chrome = { browser: 'Chrome', browser_version: '141', platform: 'Windows' };
  const paired = (over: Partial<StatusView> = {}): StatusView => status({ paired: { origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop', paired_at: 0, client: chrome }, ...over });

  async function browser(s: StatusView) {
    const all = await started(snapshot({ status: s }));
    const shown = render(PairingScreen, { app: all.app });
    await settle();
    return { ...all, ...shown };
  }

  it.each([
    [paired(), 'Connected to Chrome.'],
    [status(), 'Connected.'],
    [paired({ connected: false }), 'Paired with Chrome, not connected.'],
    [status({ connected: false, paired: null }), 'Paired, not connected.'],
    [status({ connected: false, paired_origin: null, paired: null }), 'No browser is paired.'],
  ])('says the connection in one line: %#', async (s, line) => {
    const { target } = await browser(s);
    expect(words(byTestId(target, 'browser-line'))).toBe(line);
    expect(byTestId<HTMLDetailsElement>(target, 'connection-details').open).toBe(false);
  });

  it('says it when the browser was paired just now', async () => {
    const { app, target } = await browser(paired());
    app.justPaired = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';
    flushSync();
    expect(words(byTestId(target, 'browser-line'))).toBe('Your browser is now paired with Galamay.');
  });

  it.each([
    ['firefox', 'Firefox tried to connect.'],
    ['chromium', 'A Chrome, Edge or Brave browser tried to connect.'],
  ] as const)('says that another browser tried to connect: %s', async (other, said) => {
    const { target } = await browser(paired({ connected: false, other_browser: other }));
    expect(words(byTestId(target, 'other-browser'))).toContain(said);
  });

  it('keeps the port, the data folder and the self-check in the closed details', async () => {
    const { target, app } = await browser(paired());
    const more = byTestId(target, 'connection-details');
    expect(byTestId(more, 'port').textContent).toBe('47615');
    expect(words(more)).toContain('com.galamay.desktop');
    await press(byTestId(more, 'self-check-run'));
    app.selfCheck = [{ check: 'folders', state: 'todo', detail: 'No folder yet.' }];
    flushSync();
    await press(buttonByText(more, 'Go to folders'));
    expect(app.screen).toBe('folders');
  });

  it('leads from the self-check to the sites further down, and offers no way to this page itself', async () => {
    const { target, app } = await browser(paired());
    // The page is drawn into the document, as the window has it, so that focus can move.
    const more = byTestId(target, 'connection-details');
    await press(byTestId(more, 'self-check-run'));
    app.selfCheck = [
      { check: 'extension', state: 'problem', detail: 'Not connected.' },
      { check: 'page', state: 'problem', detail: 'No chat page.' },
    ];
    flushSync();
    expect(byTestId(more, 'self-check-extension').querySelector('button')).toBeNull();
    app.screen = 'pairing';
    await press(buttonByText(byTestId(more, 'self-check-page'), 'See the sites'));
    expect(document.activeElement?.textContent).toBe('Chat sites');
    expect(app.screen).toBe('pairing');
  });

  it('says that the sites work only in the browser with the extension', async () => {
    const all = await started(snapshot({ status: paired() }));
    all.backend.sitesOverview.mockResolvedValue({ sites: [{ id: 'grok', name: 'Grok' }], chats: [], probes: [] });
    const { target } = render(PairingScreen, { app: all.app });
    await settle();
    expect(words(target)).toContain('Galamay works only in the browser with its extension.');
  });

  it('uses the other browser only after the question: unpair, then a code', async () => {
    const { target, backend } = await browser(paired());
    await press(byTestId(target, 'use-other-browser'));
    expect(words(byTestId(target, 'switch-confirm'))).toContain('Chrome is unpaired');
    expect(backend.unpair).not.toHaveBeenCalled();
    await press(buttonByText(byTestId(target, 'switch-confirm'), 'Keep paired'));
    expect(absent(target, 'switch-confirm')).toBe(true);
    expect(document.activeElement).toBe(byTestId(target, 'use-other-browser'));
    await press(byTestId(target, 'use-other-browser'));
    await press(byTestId(target, 'switch-confirm-yes'));
    expect(backend.unpair).toHaveBeenCalledTimes(1);
    expect(backend.startPairing).toHaveBeenCalledTimes(1);
    expect(absent(target, 'switch-confirm')).toBe(true);
  });

  it('starts no code when the unpairing failed, and says why', async () => {
    const { target, backend } = await browser(status());
    await press(byTestId(target, 'use-other-browser'));
    expect(words(byTestId(target, 'switch-confirm'))).toContain('The paired browser is unpaired');
    backend.unpair.mockRejectedValueOnce({ code: 'busy', message: 'Still unpairing.' });
    await press(byTestId(target, 'switch-confirm-yes'));
    expect(words(target)).not.toContain('Still unpairing.');
    backend.unpair.mockRejectedValueOnce({ code: 'failed', message: 'The pairing could not be removed.' });
    await press(byTestId(target, 'switch-confirm-yes'));
    expect(words(target)).toContain('The pairing could not be removed.');
    expect(backend.startPairing).not.toHaveBeenCalled();
    expect(absent(target, 'switch-confirm')).toBe(false);
  });

  it('lists the chat sites below', async () => {
    const all = await started(snapshot({ status: paired() }));
    all.backend.sitesOverview.mockResolvedValue({ sites: [{ id: 'grok', name: 'Grok' }], chats: [], probes: [] });
    const { target } = render(PairingScreen, { app: all.app });
    await settle();
    expect(words(byTestId(target, 'site-row'))).toContain('Grok');
  });
});

describe('A change of the mode', () => {
  it('is named only where the browser made it', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'engine', event: { event: 'mode_changed', mode: 'manual', previous: 'auto', by: 'extension' } });
    expect(app.modeNote).toBe('The browser extension changed the approval mode to Manual.');
    backend.emit({ kind: 'engine', event: { event: 'mode_changed', mode: 'auto', previous: 'manual', by: 'app' } });
    expect(app.modeNote).toBeNull();
  });
});

describe('Help', () => {
  it('gives the keys of the menu and keeps every short answer closed', async () => {
    const { app } = await started();
    const { target } = render(HelpScreen, { app, go: vi.fn() });
    expect(words(byTestId(target, 'help-keys'))).toContain('Ctrl+1 to Ctrl+9 Home, Running, History, Folders, Tools, Settings, Approvals, Help, About');
    const answers = [...target.querySelectorAll('details')];
    expect(answers.length).toBeGreaterThan(8);
    expect(answers.some((d) => d.open)).toBe(false);
    expect(words(target)).not.toMatch(/asks you first|until Galamay quits/);
  });
});

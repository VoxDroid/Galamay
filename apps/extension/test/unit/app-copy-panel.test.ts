// @vitest-environment jsdom
/** The side panel's note about a newer extension in the app. */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import App from '../../src/ui/sidepanel/App.svelte';
import { panelBrowser, settle, snapshot } from './panel-world.ts';
import { updateNoteText } from '../../src/ui/lib/text.ts';
import { validateEngineMessage } from '../../src/shared/validate.ts';
import { parsePanelMessage } from '../../src/shared/internal.ts';

describe('the words of the note', () => {
  it('say what to do for each case', () => {
    expect(updateNoteText('press_reload')).toContain('reload button');
    expect(updateNoteText('load_app_folder')).toContain('pair again');
  });

  it('the panel closes it with a message the worker takes', () => {
    expect(parsePanelMessage({ k: 'update_note_seen' })).toEqual({ k: 'update_note_seen' });
  });

  it('welcome takes the version of the app’s copy, and none', () => {
    const welcome = { v: 3, id: 'a', re: 'b', type: 'welcome', app_version: '1', path_style: 'posix' };
    expect(validateEngineMessage(welcome)).toMatchObject({ ok: true });
    expect(validateEngineMessage({ ...welcome, extension_version: '2.0.0' })).toMatchObject({ ok: true, value: { extension_version: '2.0.0' } });
    expect(validateEngineMessage({ ...welcome, extension_version: 2 })).toMatchObject({ ok: false });
  });

  it('needs no permission for what it asks the browser', () => {
    const manifest = readFileSync(path.join(import.meta.dirname, '../../src/manifest.ts'), 'utf8');
    expect(manifest).toContain("permissions: ['storage', 'sidePanel', 'alarms']");
    expect(manifest).not.toContain("'management'");
  });
});

describe('the note in the side panel', () => {
  it('is shown while the background names one, and closing it says so', async () => {
    vi.useFakeTimers();
    const b = panelBrowser();
    const shown = mount(App, { target: document.body });
    await settle();
    b.say({ k: 'snapshot', snapshot: snapshot() });
    expect(document.querySelector('[data-testid="update-note"]')).toBeNull();
    b.say({ k: 'snapshot', snapshot: snapshot({ update: 'load_app_folder' }) });
    flushSync();
    expect(document.querySelector('[data-testid="update-note"]')?.textContent).toContain('pair again');
    document.querySelector<HTMLElement>('[data-testid="dismiss-update-note"]')?.click();
    expect(b.sent()).toContainEqual({ k: 'update_note_seen' });
    void unmount(shown);
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.replaceChildren();
  });
});

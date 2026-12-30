/**
 * Loading the extension again when the app's folder holds a newer one
 * (src/background/app-copy.ts): only from that folder, only when nothing goes
 * on, never twice for one version.
 */
import { describe, expect, it, vi } from 'vitest';
import { APP_COPY_KEY, AppCopy, FROM_APP, newer, type AppCopyDeps } from '../../src/background/app-copy.ts';

function make(more: Partial<AppCopyDeps> = {}, kept?: unknown) {
  const stored: Record<string, unknown> = kept === undefined ? {} : { [APP_COPY_KEY]: kept };
  const state = { busy: false, stored, log: [] as string[] };
  const made = {
    version: '1.2.0',
    versionName: `1.2.0${FROM_APP}`,
    firefox: false,
    installType: vi.fn(() => Promise.resolve('development')),
    storage: {
      get: vi.fn((key: string) => Promise.resolve(key in stored ? { [key]: structuredClone(stored[key]) } : {})),
      set: vi.fn((v: Record<string, unknown>) => {
        Object.assign(stored, structuredClone(v));
        return Promise.resolve();
      }),
    },
    busy: () => state.busy,
    reload: vi.fn(),
    changed: vi.fn(),
    log: (line: string) => void state.log.push(line),
  };
  const deps = { ...made, ...(more as Partial<typeof made>) };
  return { copy: new AppCopy(deps), deps, state };
}

describe('versions', () => {
  it('are compared number by number, and anything else is never newer', () => {
    expect(newer('1.10.0', '1.9.9')).toBe(true);
    expect(newer('1.2.0.1', '1.2')).toBe(true);
    expect(newer('2', '1.9')).toBe(true);
    for (const [a, b] of [
      ['1.2.0', '1.2.0'],
      ['1.2', '1.2.0'],
      ['1.1.9', '1.2.0'],
      ['1.3.0-rc1', '1.2.0'],
      ['', '1.2.0'],
      ['1.3.0', 'x'],
    ] as const) {
      expect(newer(a, b), `${a} ${b}`).toBe(false);
    }
  });
});

describe('a copy loaded from the app’s folder', () => {
  it('loads itself once, after it has kept that it did', async () => {
    const { copy, deps, state } = make();
    copy.welcome('1.3.0');
    await copy.look();
    expect(deps.reload).toHaveBeenCalledTimes(1);
    expect(state.stored[APP_COPY_KEY]).toEqual({ reloadedFor: '1.3.0' });
    expect(copy.note).toBeNull();

    // The browser read an old folder: it says so instead of loading again.
    const again = make({}, state.stored[APP_COPY_KEY]);
    again.copy.welcome('1.3.0');
    await again.copy.look();
    await again.copy.look();
    expect(again.deps.reload).not.toHaveBeenCalled();
    expect(again.copy.note).toBe('press_reload');
    expect(again.deps.changed).toHaveBeenCalledTimes(1);

    // A later version is a new chance.
    again.copy.welcome('1.4.0');
    await again.copy.look();
    expect(again.deps.reload).toHaveBeenCalledTimes(1);
  });

  it('waits while something goes on', async () => {
    const { copy, deps, state } = make();
    state.busy = true;
    copy.welcome('1.3.0');
    await copy.look();
    expect(deps.reload).not.toHaveBeenCalled();
    expect(deps.storage.set).not.toHaveBeenCalled();
    state.busy = false;
    await copy.look();
    expect(deps.reload).toHaveBeenCalledTimes(1);
  });

  it('takes the record back when something began while it was written', async () => {
    const { copy, deps, state } = make();
    deps.storage.set.mockImplementationOnce((v) => {
      Object.assign(state.stored, v);
      state.busy = true;
      return Promise.resolve();
    });
    copy.welcome('1.3.0');
    await copy.look();
    expect(deps.reload).not.toHaveBeenCalled();
    state.busy = false;
    await copy.look();
    expect(deps.reload).toHaveBeenCalledTimes(1);
  });

  it.each(['installType', 'get', 'set'] as const)('stops when another app is connected while it waits for %s', async (step) => {
    const { copy, deps, state } = make();
    const other = (): void => copy.welcome(undefined);
    if (step === 'installType') deps.installType.mockImplementationOnce(() => (other(), Promise.resolve('development')));
    if (step === 'get') deps.storage.get.mockImplementationOnce(() => (other(), Promise.resolve({})));
    if (step === 'set') deps.storage.set.mockImplementationOnce((v) => (Object.assign(state.stored, v), other(), Promise.resolve()));
    copy.welcome('1.3.0');
    await copy.look();
    expect(deps.reload).not.toHaveBeenCalled();
    // The next app with a newer one is a new chance.
    copy.welcome('1.3.0');
    await copy.look();
    expect(deps.reload).toHaveBeenCalledTimes(1);
  });

  it('looks once at a time', async () => {
    const { copy, deps } = make();
    copy.welcome('1.3.0');
    await Promise.all([copy.look(), copy.look()]);
    expect(deps.installType).toHaveBeenCalledTimes(1);
  });

  it('does not load again when it cannot keep that it did', async () => {
    const { copy, deps, state } = make();
    deps.storage.set.mockRejectedValue(new Error('full'));
    copy.welcome('1.3.0');
    await copy.look();
    expect(deps.reload).not.toHaveBeenCalled();
    expect(state.log[0]).toContain('could not look');
  });

  it('does nothing for an app without a newer copy, in Firefox, or in an install the browser updates', async () => {
    for (const [version, more] of [
      [undefined, {}],
      ['1.2.0', {}],
      ['1.1.0', {}],
      ['1.3.0', { firefox: true }],
      ['1.3.0', { installType: () => Promise.resolve('normal') }],
    ] as const) {
      const { copy, deps } = make(more);
      copy.welcome(version);
      await copy.look();
      expect(deps.reload).not.toHaveBeenCalled();
      expect(copy.note).toBeNull();
    }
  });

  it('forgets the note once the app has nothing newer', async () => {
    const { copy, deps } = make({}, { reloadedFor: '1.3.0' });
    copy.welcome('1.3.0');
    await copy.look();
    expect(copy.note).toBe('press_reload');
    copy.welcome('1.2.0');
    expect(copy.note).toBeNull();
    expect(deps.changed).toHaveBeenCalledTimes(2);
  });

  it('closes the reload note until the app says it again', async () => {
    const { copy, deps } = make({}, { reloadedFor: '1.3.0' });
    copy.welcome('1.3.0');
    await copy.look();
    await copy.dismiss();
    await copy.look();
    expect(copy.note).toBeNull();
    expect(deps.storage.set).not.toHaveBeenCalled();
  });
});

describe('a copy loaded from a downloaded folder', () => {
  it('is told once how to change to the app’s folder, and never loads itself', async () => {
    for (const versionName of [undefined, '1.2.0']) {
      const { copy, deps, state } = make({ versionName }, 'not a record');
      copy.welcome('1.3.0');
      await copy.look();
      expect(copy.note).toBe('load_app_folder');
      await copy.dismiss();
      expect(copy.note).toBeNull();
      expect(state.stored[APP_COPY_KEY]).toEqual({ told: true });
      copy.welcome('1.4.0');
      await copy.look();
      expect(copy.note).toBeNull();
      expect(deps.reload).not.toHaveBeenCalled();
    }
  });

  it('closes the note even when that cannot be kept', async () => {
    const { copy, deps, state } = make({ versionName: undefined });
    copy.welcome('1.3.0');
    await copy.look();
    deps.storage.set.mockRejectedValue(new Error('full'));
    await copy.dismiss();
    expect(copy.note).toBeNull();
    expect(state.log[0]).toContain('could not keep');
  });
});

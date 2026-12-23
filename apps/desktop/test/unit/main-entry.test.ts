// The window's entry: the language is asked for first, then the app is drawn
// into the page and started.
import { describe, expect, it, vi } from 'vitest';

const asked = vi.hoisted(() => ({ calls: [] as string[] }));

// Every command of the app is noted; only the language is answered.
vi.mock('../../src/lib/backend.ts', async (original) => {
  const real = await original<typeof import('../../src/lib/backend.ts')>();
  const fake = new Proxy(real.tauriBackend, {
    get: (_, name: string) => () => {
      asked.calls.push(name);
      return name === 'language' ? Promise.resolve('en') : new Promise(() => undefined);
    },
  });
  return { ...real, tauriBackend: fake };
});

describe('The window as it starts', () => {
  it('asks for the language first, then draws itself into the page and starts', async () => {
    const root = document.createElement('div');
    root.id = 'app';
    document.body.appendChild(root);
    await import('../../src/main.ts');
    expect(asked.calls[0]).toBe('language');
    expect(asked.calls).toContain('subscribe');
    expect(root.childElementCount).toBeGreaterThan(0);
  });

  it('draws nothing into a page that has no place for it', async () => {
    document.body.replaceChildren();
    asked.calls.length = 0;
    vi.resetModules();
    await import('../../src/main.ts');
    expect(asked.calls).toContain('language');
    expect(asked.calls).not.toContain('subscribe');
    expect(document.body.childElementCount).toBe(0);
  });
});

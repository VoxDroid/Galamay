import { describe, expect, it } from 'vitest';
import SelfCheck from '../../src/lib/components/SelfCheck.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { buttonByText, byTestId, click, render, scope, settle, snapshot, started, status } from './helpers.ts';

const ready = { status: status({ connected: true, paired_origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop' }), scopes: [scope()] };

describe('the self-check', () => {
  it('does not run from Home before the setup is finished', async () => {
    const { app, backend } = await started(snapshot({ ...ready, scopes: [] }));
    render(StatusScreen, { app, go: () => undefined });
    await settle();
    expect(backend.selfCheck).not.toHaveBeenCalled();
  });

  it('waits for a click otherwise', async () => {
    const { app, backend } = await started(snapshot(ready));
    const { target } = render(SelfCheck, { app, go: () => undefined });
    await settle();
    expect(backend.selfCheck).not.toHaveBeenCalled();
    click(byTestId(target, 'self-check-run'));
    await settle();
    expect(backend.selfCheck).toHaveBeenCalledTimes(1);
  });

  it('runs once by itself where it is asked to, and leads to what needs a look', async () => {
    const { app, backend } = await started(snapshot({ ...ready, history: [] }));
    const places: string[] = [];
    const { target } = render(SelfCheck, { app, go: (s: string) => places.push(s), auto: true });
    await settle();
    expect(backend.selfCheck).toHaveBeenCalledTimes(1);
    expect(byTestId(target, 'self-check-storage').dataset['state']).toBe('ok');
    const page = byTestId(target, 'self-check-page');
    expect(page.textContent).toContain('to do');
    expect(byTestId(target, 'self-check-summary').textContent).toContain('Some lines need a look.');
    click(buttonByText(page, 'See the sites'));
    expect(places).toEqual(['pairing']);
    backend.selfCheck.mockRejectedValueOnce({ code: 'failed', message: 'The check could not be finished.' });
    click(byTestId(target, 'self-check-run'));
    await settle();
    expect(byTestId(target, 'self-check-error').textContent).toContain('could not be finished');
  });
});

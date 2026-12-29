import { describe, expect, it } from 'vitest';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import { buttonByText, byTestId, click, render, scope, settle, snapshot, started, status } from './helpers.ts';

const ready = { status: status({ connected: true, paired_origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop' }), scopes: [scope()] };

describe('the self-check on Home', () => {
  it('runs once by itself when the setup is finished and nothing was asked yet', async () => {
    const { app, backend } = await started(snapshot({ ...ready, history: [] }));
    const places: string[] = [];
    const { target } = render(StatusScreen, { app, go: (s: string) => places.push(s) });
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

  it('waits for a click under the connection details before that', async () => {
    const { app, backend } = await started(snapshot({ ...ready, scopes: [] }));
    const { target } = render(StatusScreen, { app, go: () => undefined });
    await settle();
    expect(backend.selfCheck).not.toHaveBeenCalled();
    click(byTestId(target, 'self-check-run'));
    await settle();
    expect(backend.selfCheck).toHaveBeenCalledTimes(1);
  });
});

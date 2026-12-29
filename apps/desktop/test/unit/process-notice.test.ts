// A click on a notification about a process opens Running at that process.
import { describe, expect, it } from 'vitest';
import { started } from './helpers.ts';

describe('a click on a notification about a process', () => {
  it('opens the row of the process it is about, and never over the question about closing', async () => {
    const { app, backend } = await started();
    backend.emit({ kind: 'show_processes', id: 'p2' });
    expect([app.screen, app.openedProcess]).toEqual(['processes', 'p2']);
    app.screen = 'status';
    backend.emit({ kind: 'close_requested' });
    backend.emit({ kind: 'show_processes', id: 'p3' });
    expect([app.screen, app.openedProcess]).toEqual(['status', 'p2']);
  });
});

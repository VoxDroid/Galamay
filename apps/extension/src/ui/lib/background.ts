/**
 * A port from an extension page (side panel, pairing page) to the background
 * worker. The worker can be stopped by the browser at any time, which closes
 * the port; this helper reconnects and subscribes again.
 */
import { PANEL_PORT, type BgToPanel, type PanelToBg } from '../../shared/internal.ts';

export interface BackgroundLink {
  post(m: PanelToBg): void;
  close(): void;
}

function isBgToPanel(x: unknown): x is BgToPanel {
  if (typeof x !== 'object' || x === null) return false;
  const k = (x as { k?: unknown }).k;
  return k === 'snapshot' || k === 'pair_result' || k === 'refused' || k === 'attach_result';
}

/**
 * onLost is called when the worker went away: anything it was doing for this
 * page (a pairing, for one) did not finish and gets no answer. `held` is asked
 * on every connection: what this page still has open, which a new worker does
 * not know.
 */
export function connectBackground(onMessage: (m: BgToPanel) => void, onLost?: () => void, held?: () => PanelToBg[]): BackgroundLink {
  let port: chrome.runtime.Port | null = null;
  let closed = false;
  let retryMs = 100;
  const pending: PanelToBg[] = [];

  const open = (): void => {
    if (closed) return;
    const p = chrome.runtime.connect({ name: PANEL_PORT });
    port = p;
    p.onMessage.addListener((raw: unknown) => {
      retryMs = 100;
      if (isBgToPanel(raw)) onMessage(raw);
    });
    p.onDisconnect.addListener(() => {
      if (chrome.runtime.lastError) {
        // Expected when the worker restarts.
      }
      if (port === p) port = null;
      if (!closed) {
        onLost?.();
        setTimeout(open, retryMs);
        retryMs = Math.min(retryMs * 2, 3000);
      }
    });
    p.postMessage({ k: 'subscribe' } satisfies PanelToBg);
    for (const m of held?.() ?? []) p.postMessage(m);
    while (pending.length > 0) {
      const m = pending.shift();
      if (m) p.postMessage(m);
    }
  };

  open();

  return {
    post(m) {
      if (port === null) {
        pending.push(m);
        return;
      }
      try {
        port.postMessage(m);
      } catch {
        pending.push(m);
      }
    },
    close() {
      closed = true;
      port?.disconnect();
      port = null;
    },
  };
}

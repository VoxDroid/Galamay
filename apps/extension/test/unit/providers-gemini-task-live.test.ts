// @vitest-environment jsdom
/** A Gemini Task chat as read live on 2026-12-25: the Chat design's elements, a question of Gemini's own, and what tells the mode. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { geminiProvider as spec } from '../../src/providers/gemini.ts';
import { start, stop } from './provider-fixtures.ts';

const COMPOSER = '<rich-textarea><div class="ql-editor" contenteditable="true"></div></rich-textarea>';
const QUESTION = `<remy-elicitation-card><div role="region"><div>Which color do you pick?</div>
  <button type="submit" aria-label="Close"></button><div role="button">1 red</div><div role="button">2 green</div><button type="submit">Submit</button>
</div></remy-elicitation-card>`;
const reply = (text: string, end = '<message-actions></message-actions>', more = ''): string => `<model-response>
  <spark-thinking-steps><div role="status">Generated the requested JSON test output</div></spark-thinking-steps>
  <spark-waiting-for-user-banner>${more}</spark-waiting-for-user-banner>
  <message-content>${text}</message-content>${end}</model-response>`;

const nodes = (html: string): Node[] => [...new DOMParser().parseFromString(html, 'text/html').body.childNodes].map((n) => document.importNode(n, true));

const page = (o: { task?: boolean; box?: string; turns?: string } = {}): void => {
  history.replaceState(null, '', '/app/0123456789abcdef');
  const html = `<chat-window class="${o.task === false ? '' : 'is-remy-mode'}"><div id="chat-history"><user-query><div class="query-text"><p class="query-text-line">Test</p></div></user-query>
    ${o.turns ?? reply('<p>Here it is.</p>')}</div><input-container>${o.box ?? COMPOSER}</input-container></chat-window>`;
  document.body.replaceChildren(...nodes(html));
};

afterEach(() => {
  stop();
  document.body.replaceChildren();
});

describe('a Gemini Task chat with the Chat design', () => {
  it('is ready, and says it is a Task chat', () => {
    page();
    const { a } = start(spec);
    expect(a.state()).toBe('ready');
    expect(a.pageMode()).toBe('task');
  });

  it('a chat of the other mode is still said to be a Chat', () => {
    page({ task: false });
    expect(start(spec).a.pageMode()).toBe('chat');
  });

  it('waits for the user while Gemini asks a question in the place of the message box', () => {
    page({ box: QUESTION, turns: reply('', '') });
    const { a } = start(spec);
    expect(a.state()).toBe('needs_user');
    expect(a.notes()).toContain('site_asks');
    document.querySelector('remy-elicitation-card')?.replaceWith(...nodes(COMPOSER));
    expect(a.state()).toBe('ready');
    expect(a.notes()).not.toContain('site_asks');
  });

  it('waits for the user while the banner in a reply says something', () => {
    page({ turns: reply('', '', '<div>Waiting for you<button>Allow</button></div>') });
    expect(start(spec).a.state()).toBe('needs_user');
  });

  it('says yes when Gemini asks whether to cancel the reply, and presses nothing when it does not ask', async () => {
    vi.useFakeTimers();
    try {
      page({ box: `${COMPOSER}<div class="send-button stop"><button aria-label="Stop response">Stop</button></div>` });
      const { a } = start(spec);
      const pressed: string[] = [];
      document.addEventListener('click', (e) => pressed.push((e.target as HTMLElement).textContent));
      expect(a.stop()).toBe(true);
      await vi.advanceTimersByTimeAsync(4000);
      expect(pressed).toEqual(['Stop']);
      expect(a.stop()).toBe(true);
      document.body.append(...nodes('<mat-dialog-container role="dialog"><response-generation-cancel-dialog><button data-test-id="close-button">No</button><button data-test-id="confirm-cancel-button">Yes, cancel</button></response-generation-cancel-dialog></mat-dialog-container>'));
      await vi.advanceTimersByTimeAsync(4000);
      expect(pressed).toEqual(['Stop', 'Stop', 'Yes, cancel']);
    } finally {
      vi.useRealTimers();
    }
  });

  it('types nothing while the question is open, and never presses in it', async () => {
    page({ box: QUESTION, turns: reply('', '') });
    const { a } = start(spec);
    await expect(a.send('[galamay results]')).resolves.toMatchObject({ ok: false });
    for (const b of document.querySelectorAll('remy-elicitation-card button, remy-elicitation-card [role="button"]')) expect(b.closest(spec.neverPress ?? '')).not.toBeNull();
  });
});

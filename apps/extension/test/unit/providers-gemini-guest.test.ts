// @vitest-environment jsdom
/** Gemini without an account: the dialog read live on 2026-12-24, with the site's style names left out. */
import { afterEach, describe, expect, it } from 'vitest';
import { geminiProvider as spec } from '../../src/providers/gemini.ts';
import { start, stop } from './provider-fixtures.ts';

const COMPOSER = '<rich-textarea><div class="ql-editor" contenteditable="true"></div></rich-textarea>';
const BANNER = '<sign-in-nudge><gem-banner><div class="body-text">Sign in to connect to Google apps, create images, and more</div><button>Sign in</button></gem-banner></sign-in-nudge>';
const DIALOG = `<mat-dialog-container role="dialog"><sign-in-nudge-dialog><gem-dialog>
  <h1 data-test-id="gem-dialog-title">Sign in to keep chatting</h1>
  <gem-button data-test-id="cancel-button"><button>Not now</button></gem-button><button>Sign in</button>
</gem-dialog></sign-in-nudge-dialog></mat-dialog-container>`;

const page = (extra: string): void => {
  history.replaceState(null, '', '/app/0123456789abcdef');
  const parsed = new DOMParser().parseFromString(`<main><div id="chat-history"></div>${COMPOSER}</main>${extra}`, 'text/html');
  document.body.replaceChildren(...[...parsed.body.childNodes].map((n) => document.importNode(n, true)));
};

afterEach(() => {
  stop();
  document.body.replaceChildren();
});

describe('Gemini for a guest', () => {
  it('can be used while only the sign-in banner is there', () => {
    page(BANNER);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('tells the dialog that stops the chat, and sends nothing under it', async () => {
    page(BANNER + DIALOG);
    const { a } = start(spec);
    expect(a.state()).toBe('signed_out');
    await expect(a.send('[galamay results]')).resolves.toEqual({ ok: false, error: 'provider_signed_out' });
  });

  it('goes on once "Not now" has taken the dialog away', () => {
    page(DIALOG);
    const { a } = start(spec);
    document.querySelector('mat-dialog-container')?.remove();
    expect(a.state()).toBe('ready');
  });

  it('never presses a button of the dialog', () => {
    page(DIALOG);
    for (const b of document.querySelectorAll('sign-in-nudge-dialog button')) expect(b.closest(spec.neverPress ?? '')).not.toBeNull();
  });
});

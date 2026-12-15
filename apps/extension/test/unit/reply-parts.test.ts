// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { readReply } from '../../src/content/extract.ts';
import { openRouterProvider } from '../../src/providers/openrouter.ts';

function reply(html: string): Element {
  const el = document.createElement('div');
  el.setAttribute('data-testid', 'assistant-message');
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  el.append(...Array.from(body.childNodes).map((n) => document.importNode(n, true)));
  return el;
}

describe('a reply drawn as several content elements', () => {
  it('reads the words and the code box of an OpenRouter reply that holds them in two bubbles', () => {
    const el = reply(
      '<span>Model name</span>' +
        '<div><div data-message-bubble="assistant"><p>Listing the folder.</p></div></div>' +
        '<div><div data-message-bubble="assistant"><div class="group/codeblock"><div>galamay</div><pre><code>{"calls":[]}\n</code></pre></div></div></div>',
    );
    expect(readReply(el, openRouterProvider)).toBe('Listing the folder.\n\n```galamay\n{"calls":[]}\n```');
  });

  it('reads one bubble as before', () => {
    const el = reply('<span>Model name</span><div data-message-bubble="assistant"><p>Only words.</p></div>');
    expect(readReply(el, openRouterProvider)).toBe('Only words.');
  });

  it('does not read a content element twice when one sits inside another', () => {
    const el = reply('<div data-message-bubble="assistant"><p>Outer.</p><div data-message-bubble="assistant"><p>Inner.</p></div></div>');
    expect(readReply(el, openRouterProvider)).toBe('Outer.\n\nInner.');
  });
});

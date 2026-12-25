// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { chatGptProvider } from '../../src/providers/chatgpt.ts';
import { claudeAiProvider } from '../../src/providers/claudeai.ts';

function page(html: string): Document {
  return new DOMParser().parseFromString(`<!doctype html><body>${html}</body>`, 'text/html');
}

describe('Claude: the message limit (2026-12-15)', () => {
  const sel = claudeAiProvider.states.messageCap ?? 'x-none';

  it('is told by the blocked row above the message box', () => {
    expect(page('<div data-composer-send-blocked=""><span>words</span></div>').querySelector(sel)).not.toBeNull();
  });

  it('is told by the limit dialog', () => {
    expect(page('<div role="dialog" data-perf-overlay="message_limit_modal"></div>').querySelector(sel)).not.toBeNull();
  });

  it('is not told on a page with neither, nor by another dialog', () => {
    expect(page('<div role="dialog" data-perf-overlay="other"></div><p>out of free messages</p>').querySelector(sel)).toBeNull();
  });

  it('bars a press in both', () => {
    expect(claudeAiProvider.neverPress).toBe(sel);
  });
});

describe('ChatGPT: the notices that it takes no more messages (2026-12-15)', () => {
  const rule = chatGptProvider.states.messageCapText;
  const re = new RegExp(rule?.pattern ?? 'x^', 'i');
  const told = (html: string): boolean => {
    const el = page(html).querySelector(rule?.selector ?? 'x-none');
    return el !== null && re.test(el.textContent);
  };

  it('tells a chat too long, a wait and the hourly limit', () => {
    expect(told('<aside role="status"><h3>Context window full</h3><button>New chat</button></aside>')).toBe(true);
    // Read live on 2026-12-25.
    expect(told('<aside role="status" aria-live="polite"><h3>Chat memory full</h3><div>Start a new chat with an automatic summary of this conversation, or upgrade to continue here with expanded memory in every chat.</div><button>New chat</button><button>Upgrade to Plus</button></aside>')).toBe(true);
    expect(told('<aside role="status"><div>We\'re doing a quick check to keep ChatGPT reliable. Try again after 8:51 PM.</div></aside>')).toBe(true);
    expect(told('<aside role="alert"><div>You\'ve reached our limit of messages per hour. Please try again later.</div><button>Retry</button></aside>')).toBe(
      true,
    );
  });

  it('does not tell another notice in the same place, nor the words elsewhere', () => {
    expect(told('<aside role="status"><div>Memory updated</div></aside>')).toBe(false);
    expect(told('<div><h3>Context window full</h3></div>')).toBe(false);
  });

  it('bars a press in the notices', () => {
    const d = page('<aside role="status"><button id="a">Upgrade</button></aside><aside role="alert"><button id="b">Retry</button></aside>');
    expect(d.querySelector('#a')?.closest(chatGptProvider.neverPress ?? 'x-none')).not.toBeNull();
    expect(d.querySelector('#b')?.closest(chatGptProvider.neverPress ?? 'x-none')).not.toBeNull();
  });
});

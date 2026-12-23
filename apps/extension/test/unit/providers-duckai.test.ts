// @vitest-environment jsdom
/**
 * Duck.ai, against pages built from the recording of 2026-12-22
 * (test/fixtures/providers/duckai). Ids and texts are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { duckAiProvider as spec } from '../../src/providers/duckai.ts';
import { readCodeBox } from '../../src/content/extract.ts';
import { parseRequest } from '../../src/content/fold.ts';
import { pageTitle } from '../../src/shared/client.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, LONG_CALL, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

const RECORDED = '2026-12-22';
const OTHER = '99999999-8888-4777-8666-555555555555';
const page = (state: string, path = `/?chatID=${UUID}`): void => load('duckai', state, path, RECORDED);
const box = (): HTMLTextAreaElement => $('textarea[name="user-prompt"]') as HTMLTextAreaElement;
const sendButton = (): HTMLButtonElement => $('button[type="submit"]') as HTMLButtonElement;
const stopButton = (): HTMLButtonElement => $('button[aria-label="Stop generating"]') as HTMLButtonElement;
const element = (html: string): HTMLElement => {
  const el = new DOMParser().parseFromString(html, 'text/html').body.firstElementChild;
  if (!el) throw new Error('no element');
  return document.importNode(el, true) as HTMLElement;
};
const awaiting = (a: ReturnType<typeof start>['a']): void => {
  a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
};

/** A code box as the site draws it: one element per line in `code`, token elements inside, nothing between the lines. */
function codeBox(lines: string[], opts: { lang?: string; emptyHolds?: '' | '\n'; endEach?: boolean } = {}): HTMLElement {
  const block = element(
    '<div data-streamdown="code-block"><div data-streamdown="code-block-header"><span></span></div>' +
      '<div data-streamdown="code-block-actions"><button type="button"></button></div>' +
      '<div data-streamdown="code-block-body"><pre><code></code></pre></div></div>',
  );
  block.setAttribute('data-language', opts.lang ?? 'galamay');
  const code = block.querySelector('code');
  for (const line of lines) {
    const row = document.createElement('span');
    if (line === '') row.textContent = opts.emptyHolds ?? '';
    else {
      for (const token of line.match(/.{1,7}/g) ?? []) row.append(Object.assign(document.createElement('span'), { textContent: token }));
      if (opts.endEach === true) row.append('\n');
    }
    code?.append(row);
  }
  return block;
}

/** A reply row as the site draws it, `markdown` in its place. */
function replyRow(markdown: Node | string, model = 'GPT-6 Luna', turn = 0): HTMLElement {
  const row = element(
    `<div id="${UUID}assistant-message-${turn}-1" data-activeresponse="true"><h3 data-response-heading="">Duck.ai said</h3>` +
      `<div><div><div id="heading-${turn}"><strong><strong></strong></strong></div></div></div>` +
      '<div><div><div data-citation-scope="true"><div><div><div></div></div></div></div></div></div>' +
      '<div data-message-actions="true"><button type="button">2nd Opinion</button><button type="button">Switch model</button></div></div>',
  );
  const name = row.querySelector('strong strong');
  if (name) name.textContent = model;
  row.querySelector('[data-citation-scope] > div > div > div')?.append(markdown);
  return row;
}

/** Puts `markdown` into the reply of the page. */
function write(markdown: Node | string): void {
  $('[data-citation-scope] > div > div > div').replaceChildren(markdown);
}

/** The page as it behaves live: Send follows the composer; a click adds the user row, then the reply row, and enables Stop. */
function livePage(): { sent: string[] } {
  const sent: string[] = [];
  const button = sendButton();
  box().addEventListener('input', () => {
    button.disabled = box().value === '';
  });
  button.addEventListener('click', (e) => {
    e.preventDefault();
    sent.push(box().value);
    let list = document.querySelector('main > div');
    if (list === null) {
      list = document.createElement('div');
      $('main').prepend(list);
    }
    const row = element(
      '<div data-testid="user-message" data-user-prompt="true"><h3>You said</h3><div><div><p></p></div><div><button type="button">Edit</button></div></div></div>',
    );
    const p = row.querySelector('p');
    if (p) p.textContent = box().value;
    document.querySelector('[data-testid="model-picker-button"]')?.remove();
    list.append(row, replyRow(''));
    box().value = '';
    button.disabled = true;
    stopButton().disabled = false;
  });
  return { sent };
}

const PRETTY = [
  '{',
  '  "calls": [',
  '    {',
  '      "id": "c1",',
  '',
  '      "tool": "fs.write",',
  '      "args": {',
  '        "path": "C:/test/a.txt",',
  '        "content": "first &amp; <b>",',
  '   ',
  '        "create_dirs": true',
  '      }',
  '    }',
  '',
  '',
  '  ]',
  '}',
];

describe('Duck.ai', () => {
  it('is served on duck.ai only, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://duck.ai']);
    expect(spec.matches).toEqual(['https://duck.ai/*']);
  });

  it.each([
    ['/', null, true],
    [`/?chatID=${UUID}`, UUID, true],
    [`/?x=1&chatID=${UUID}&y=2`, UUID, true],
    [`/?chatID=${UUID}#a`, UUID, true],
    ['/?chatID=', null, true],
    ['/?chatID=not-an-id', null, true],
    [`/?chatID=${UUID}0`, null, true],
    [`/?chatID=${UUID}%20x`, null, true],
    [`/?otherchatID=${UUID}`, null, true],
    [`/?chatid=${UUID}`, null, true],
    [`/#/?chatID=${UUID}`, null, true],
    [`/settings?chatID=${UUID}`, null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    page('finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('the daily limit is the banner with the message box locked, not a banner alone nor while a reply is written', () => {
    page('finished-plain');
    const banner = document.createElement('div');
    banner.setAttribute('role', 'alert');
    banner.setAttribute('data-testid', 'UsageLimitBanner');
    banner.textContent = 'Daily limit reached';
    document.body.prepend(banner);
    const { a } = start(spec);
    expect(a.state()).toBe('ready');
    expect(a.underChip()).toBeNull();
    ($('textarea[name="user-prompt"]') as HTMLTextAreaElement).disabled = true;
    expect(a.state()).toBe('message_cap');
    // What the chip stays off.
    expect(a.underChip()).toBe(banner);
    ($('button[aria-label="Stop generating"]') as HTMLButtonElement).disabled = false;
    expect(a.state()).toBe('busy');
  });

  it('page states: a new chat is ready without a list; Stop enabled is busy; Stop disabled is ready', () => {
    page('idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    page('streaming');
    expect(start(spec).a.state()).toBe('busy');
    stop();
    page('finished-galamay');
    expect(document.querySelector('button[aria-label="Stop generating"]')).not.toBeNull();
    expect(start(spec).a.state()).toBe('ready');
  });

  it('reads the long request byte for byte; the headings, the model and the actions are left out', () => {
    page('finished-galamay');
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${LONG_CALL}\n\`\`\``]);
  });

  it('reads inline code, the escape check, a box with empty and blank lines and a list exactly', () => {
    page('finished-plain');
    expect(replies(spec)).toEqual([
      `\`\`\`galamay\n${CALL}\n\`\`\``,
      `The \`npm test\` command:\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\n\`\`\`\nalpha\n\n    indented by four\n   \n&amp; omega\n\`\`\`\n\n1. first\n2. second`,
    ]);
  });

  it.each([
    ['empty lines as empty elements', {}],
    ['empty lines as a line break', { emptyHolds: '\n' as const }],
    ['a line break at the end of every line', { emptyHolds: '\n' as const, endEach: true }],
  ])('a request over many lines comes through exactly: %s', (_name, opts) => {
    page('finished-galamay');
    write(codeBox(PRETTY, opts));
    const code = PRETTY.join('\n');
    // Read as the reply that is parsed.
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${code}\n\`\`\``]);
    // Read as the box that is collapsed.
    const read = readCodeBox($(spec.fold?.request ?? ''), spec.codeBlock);
    expect(read).toEqual({ code, language: 'galamay' });
    expect(parseRequest(code, 'galamay')).toEqual(['fs.write']);
  });

  it('empty lines at the start of a box are kept, and a box with its text in one piece is read as it is', () => {
    page('finished-galamay');
    write(codeBox(['', 'a', '  ', 'b'], { lang: 'text' }));
    expect(replies(spec)).toEqual(['```text\n\na\n  \nb\n```']);
    const plain = codeBox([]);
    const code = plain.querySelector('code');
    if (code) code.textContent = 'one\n\ntwo';
    write(plain);
    expect(replies(spec)).toEqual(['```galamay\none\n\ntwo\n```']);
  });

  it('the request box is collapsed once the reply is finished, read with its lines', async () => {
    page('finished-galamay');
    write(codeBox(PRETTY));
    const { a } = start(spec);
    a.setCollapse(true);
    await flush();
    await vi.advanceTimersByTimeAsync(1000);
    expect(document.querySelector('galamay-fold')?.nextElementSibling?.getAttribute('data-streamdown')).toBe('code-block');
    expect(a.traceList().map((t) => t.text)).toContain('fold request n=1');
  });

  it('only the active answer of a turn is read', () => {
    page('finished-plain');
    const other = replyRow('Another answer.');
    other.setAttribute('data-activeresponse', 'false');
    $('[data-activeresponse="true"]').before(other);
    expect(replies(spec)).toHaveLength(2);
    expect(replies(spec).join()).not.toContain('Another answer.');
  });

  it('the user text is read as typed, without the screen reader heading and the buttons', () => {
    page('finished-plain');
    const users = document.querySelectorAll(spec.userMessage);
    expect(users).toHaveLength(2);
    const text = users[1]?.querySelector(spec.userText?.selector ?? '');
    expect(text?.textContent).toBe('Repeat the escape check, then show `npm test` in ticks.\n\n* and keep **these** signs');
  });

  it('the model is the last reply\'s heading; the start page\'s picker, which writes it shorter, is not read', () => {
    page('idle', '/');
    expect(start(spec).a.modelName()).toBe('');
    stop();
    page('finished-plain');
    const { a } = start(spec);
    const list = $('main > div');
    expect(a.modelName()).toBe('GPT-6 Luna');
    list.append(replyRow('Hi.', 'Mistral Small', 2));
    expect(a.modelName()).toBe('Mistral Small');
    // A reply whose heading is not drawn yet names nothing: the last name stands.
    const next = replyRow('', '', 3);
    next.querySelector('[id^="heading-"]')?.remove();
    list.append(next);
    expect(a.modelName()).toBe('');
  });

  it('the start page\'s long name is no title; a chat\'s title is told whole', () => {
    const title = (doc: string): string => pageTitle(doc, [spec.name], { noTitlePattern: spec.noTitlePattern }, true, UUID);
    expect(title('Duck.ai by DuckDuckGo. Private AI chat. Free.')).toBe('');
    expect(title('Sorting the photos - by year')).toBe('Sorting the photos - by year');
  });

  it('only Send and Stop are ever pressed: stop does nothing while Stop is disabled', () => {
    page('finished-plain');
    let pressed = 0;
    for (const b of Array.from(document.querySelectorAll('button'))) b.addEventListener('click', () => (pressed += 1));
    const { a } = start(spec);
    expect(a.stop()).toBe(false);
    expect(pressed).toBe(0);
    const others = document.querySelectorAll('[data-message-actions] button, [data-testid="duckai-attach-button"], [data-testid="duckai-reasoning-button"]');
    for (const b of Array.from(others)) expect(b.closest(spec.neverPress ?? 'none')).not.toBeNull();
    expect(sendButton().closest(spec.neverPress ?? 'none')).toBeNull();
    expect(stopButton().closest(spec.neverPress ?? 'none')).toBeNull();
    stopButton().disabled = false;
    expect(a.stop()).toBe(true);
    expect(pressed).toBe(1);
  });

  it('a reply ends only when Stop is disabled again: not with its row of actions, not on a pause', async () => {
    page('streaming');
    const { a, done } = start(spec);
    awaiting(a);
    await flush();
    write(element('<p>Half of the answer</p>'));
    await flush();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(document.querySelector('[data-message-actions]')).not.toBeNull();
    expect(done).toEqual([]);
    write(element('<p>Half of the answer, and the rest.</p>'));
    stopButton().disabled = true;
    await flush();
    await vi.advanceTimersByTimeAsync(3000);
    expect(done).toEqual([{ turn: 1, text: 'Half of the answer, and the rest.', complete: true }]);
  });

  it('in another language Stop is not found: no reply is taken as finished', async () => {
    page('streaming');
    stopButton().setAttribute('aria-label', 'Arreter');
    const { a, done } = start(spec);
    awaiting(a);
    await flush();
    write(element('<p>Half of the answer</p>'));
    await flush();
    await vi.advanceTimersByTimeAsync(600_000);
    expect(done).toEqual([]);
    expect(a.state()).toBe('needs_user');
  });

  it('Galamay sets the textarea value and clicks Send, also without its English label; the id that comes with the reply keeps the chat', async () => {
    page('idle', '/');
    sendButton().setAttribute('aria-label', 'Enviar');
    const live = livePage();
    const { a, done, expects } = start(spec);
    const text = `[galamay results]\n${'x'.repeat(12_000)}\n\nlast`;
    const res = a.send(text);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(res).resolves.toEqual({ ok: true });
    expect(live.sent).toEqual([text]);
    expect(expects).toEqual([1]);
    expect(a.state()).toBe('busy');
    write(codeBox(PRETTY));
    stopButton().disabled = true;
    history.replaceState(null, '', `/?chatID=${UUID}`);
    await flush();
    await vi.advanceTimersByTimeAsync(5000);
    expect(a.chatId()).toBe(UUID);
    expect(done).toEqual([{ turn: 1, text: `\`\`\`galamay\n${PRETTY.join('\n')}\n\`\`\``, complete: true }]);
  });

  it('another chat in the query, or the new chat, is another conversation', () => {
    page('finished-plain');
    const { a } = start(spec);
    const first = a.conv();
    history.replaceState(null, '', `/?chatID=${OTHER}`);
    a.evaluate();
    const second = a.conv();
    expect(second.chatId).toBe(OTHER);
    expect(second.session).not.toBe(first.session);
    history.replaceState(null, '', '/');
    a.evaluate();
    expect(a.conv().chatId).toBeNull();
    expect(a.conv().session).not.toBe(second.session);
  });

  it('a reply on the page at load is history', async () => {
    page('finished-galamay');
    const { a, done } = start(spec);
    awaiting(a);
    await flush();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(done).toEqual([]);
  });

});

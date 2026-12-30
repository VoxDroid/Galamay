/**
 * The content script as a whole (src/content/main.ts), on a page with the
 * structure of the mock chat and a made-up browser: the ports it opens to the
 * background are driven by the test, and everything it posts is checked by
 * the rules the background checks it with.
 *
 * Each `startContent` loads the script anew on a new page. What the user does
 * and what the page does look the same to jsdom (no event is trusted), so an
 * event of the user's is marked here; the adapter trusts only those.
 */
import { expect, vi } from 'vitest';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { parseContentMessage, type ContentToBg } from '../../src/shared/internal.ts';
import { box, el, openPage } from './adapter-page.ts';

declare const jsdom: { reconfigure(o: { url: string }): void };

export const ORIGIN = 'http://127.0.0.1:47690';

type Kind = ContentToBg['k'];
export type Sent<K extends Kind> = Extract<ContentToBg, { k: K }>;

export interface FakePort {
  readonly name: string;
  readonly sent: ContentToBg[];
  open: boolean;
  postMessage(m: ContentToBg): void;
  onMessage: { addListener(l: (m: unknown) => void): void };
  onDisconnect: { addListener(l: () => void): void };
  /** The background says `m`. */
  deliver(m: unknown): void;
  /** The port closes from the background's side: the worker is gone, or with `byChoice` it closed it itself. */
  drop(byChoice?: boolean): void;
}

const neverFails = (): boolean => false;

export const world = {
  ports: [] as FakePort[],
  /** When each connection was asked for (ms), also the refused ones. */
  tries: [] as number[],
  /** `runtime.connect` throws. */
  refuses: false,
  /** The extension was reloaded or removed: it has no id any more, or reading it throws. */
  gone: false as false | 'no_id' | 'throws',
  /** A post on an open port throws while this says so. */
  postFails: neverFails as (m: ContentToBg) => boolean,
  hidden: false,
  /** What was posted that the background would refuse. */
  invalid: [] as unknown[],
  /** The closed shadow roots made by Galamay's own elements. */
  roots: [] as ShadowRoot[],
  /** The files the page was handed through the message box. */
  files: [] as File[],
  /** The texts the site sent as the user's messages. */
  taken: [] as string[],
  /** What the script sent with `runtime.sendMessage`. */
  messages: [] as unknown[],
  /** The extension's address is Firefox's. */
  firefox: false,
  /** `runtime.sendMessage` fails: it throws, or its promise is refused. */
  sendFails: false as false | 'throws' | 'refused',
};

const byUser = new WeakSet<Event>();
const listeners: Array<[EventTarget, string, EventListenerOrEventListenerObject, boolean | AddEventListenerOptions | undefined]> = [];
const observers: MutationObserver[] = [];

function makePort(name: string): FakePort {
  const onMessage: Array<(m: unknown) => void> = [];
  const onDisconnect: Array<() => void> = [];
  const port: FakePort = {
    name,
    sent: [],
    open: true,
    postMessage: (m) => {
      if (!port.open) throw new Error('Attempting to use a disconnected port object');
      if (world.postFails(m)) throw new Error('the message could not be posted');
      const copy = structuredClone(m);
      if (parseContentMessage(copy) === null) world.invalid.push(copy);
      port.sent.push(copy);
    },
    onMessage: { addListener: (l) => void onMessage.push(l) },
    onDisconnect: { addListener: (l) => void onDisconnect.push(l) },
    deliver: (m) => {
      for (const l of onMessage) l(m);
    },
    drop: (byChoice = false) => {
      port.open = false;
      // The browser says why only when nobody asked for the port to close.
      runtime.lastError = byChoice ? undefined : { message: 'Could not establish connection. Receiving end does not exist.' };
      for (const l of onDisconnect) l();
      runtime.lastError = undefined;
    },
  };
  return port;
}

const runtime: {
  readonly id: string | undefined;
  lastError: { message: string } | undefined;
  getURL: (path: string) => string;
  connect: (o: { name: string }) => FakePort;
  sendMessage: (m: unknown) => Promise<unknown>;
} = {
  get id(): string | undefined {
    if (world.gone === 'throws') throw new Error('Extension context invalidated.');
    return world.gone === false ? 'galamay-test' : undefined;
  },
  /** Set while a port is told it is closed, as the browser does with the reason. */
  lastError: undefined,
  getURL: (path) => `${world.firefox ? 'moz-extension' : 'chrome-extension'}://galamay-test/${path}`,
  sendMessage: (m) => {
    if (world.sendFails === 'throws') throw new Error('Extension context invalidated.');
    world.messages.push(m);
    return world.sendFails === 'refused' ? Promise.reject(new Error('no receiving end')) : Promise.resolve();
  },
  connect: ({ name }) => {
    world.tries.push(Date.now());
    if (world.refuses || world.gone !== false) throw new Error('Could not establish connection.');
    const port = makePort(name);
    world.ports.push(port);
    return port;
  },
};

/** The mock chat's page, with the message box in a form as sites have it. It takes pasted files and draws their names. */
function buildPage(): void {
  openPage((text) => {
    world.taken.push(text);
    const list = document.querySelector('#messages');
    list?.append(el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': `u-${String(world.taken.length)}` } }));
  });
  const form = el('form', { id: 'box' });
  box().before(form);
  form.append(box());
  box().addEventListener('paste', (e) => {
    const data = e.clipboardData;
    for (const f of Array.from(data?.files ?? [])) {
      e.preventDefault();
      world.files.push(f);
      form.append(el('div', { class: 'file', text: f.name, attrs: { title: f.name } }));
    }
  });
}

export interface Start {
  /** What differs from the mock provider. */
  spec?: Partial<ProviderSpec>;
  /** The address on the mock origin. */
  path?: string;
  url?: string;
  /** Changes the page before the script starts. */
  prepare?: () => void;
}

export async function startContent(o: Start = {}): Promise<void> {
  vi.resetModules();
  world.ports = [];
  world.tries = [];
  world.refuses = false;
  world.gone = false;
  world.postFails = () => false;
  world.hidden = false;
  world.invalid = [];
  world.roots = [];
  world.files = [];
  world.taken = [];
  world.messages = [];
  world.sendFails = false;

  jsdom.reconfigure({ url: `${ORIGIN}/c/chat1` });
  document.title = '';
  buildPage();
  if (o.url !== undefined) jsdom.reconfigure({ url: o.url });
  else history.replaceState(null, '', o.path ?? '/c/chat1');
  o.prepare?.();

  for (const target of [window, document] as EventTarget[]) {
    const add = target.addEventListener.bind(target);
    vi.spyOn(target, 'addEventListener').mockImplementation((type: string, l: EventListenerOrEventListenerObject | null, opts?: boolean | AddEventListenerOptions) => {
      if (l === null) return;
      listeners.push([target, type, l, opts]);
      add(type, l, opts);
    });
  }
  const Observer = window.MutationObserver;
  vi.stubGlobal(
    'MutationObserver',
    class extends Observer {
      constructor(cb: MutationCallback) {
        super(cb);
        observers.push(this);
      }
    },
  );
  const attach: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
    const root = Reflect.apply(attach as (init: ShadowRootInit) => ShadowRoot, this, [init]);
    world.roots.push(root);
    return root;
  });
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (world.hidden ? 'hidden' : 'visible') });
  vi.stubGlobal('chrome', { runtime });
  vi.doMock('../../src/content/adapter.ts', async (importOriginal) => {
    const real = await importOriginal<typeof import('../../src/content/adapter.ts')>();
    class Trusting extends real.ChatAdapter {
      constructor(...[spec, win, hooks, opts]: ConstructorParameters<typeof real.ChatAdapter>) {
        super(spec, win, hooks, { ...opts, isTrusted: (e) => e.isTrusted || byUser.has(e) });
      }
    }
    return { ...real, ChatAdapter: Trusting };
  });
  vi.doMock('../../src/content/chip.ts', async (importOriginal) => {
    const real = await importOriginal<typeof import('../../src/content/chip.ts')>();
    class Trusting extends real.StatusChip {
      constructor(win: ConstructorParameters<typeof real.StatusChip>[0], opts: ConstructorParameters<typeof real.StatusChip>[1]) {
        super(win, { ...opts, isTrusted: (e) => e.isTrusted || byUser.has(e) });
      }
    }
    return { ...real, StatusChip: Trusting };
  });
  const mock = await import('../../src/providers/mock.ts');
  Object.assign(mock.mockProvider, o.spec);
  await import('../../src/content/main.ts');
}

/** The page is closed: nothing of this script's runs on. Fails when it posted something the background would refuse. */
export function stopContent(): void {
  const invalid = world.invalid;
  vi.clearAllTimers();
  for (const o of observers.splice(0)) o.disconnect();
  for (const [target, type, l, opts] of listeners.splice(0)) target.removeEventListener(type, l, opts);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.doUnmock('../../src/content/adapter.ts');
  vi.doUnmock('../../src/content/chip.ts');
  document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
  expect(invalid).toEqual([]);
}

export const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);

/** The port the script opened last. */
export function port(): FakePort {
  const p = world.ports.at(-1);
  if (p === undefined) throw new Error('no port');
  return p;
}
export const deliver = (m: unknown): void => port().deliver(m);

/** Everything of kind `k` posted on any port, oldest first. */
export function posted<K extends Kind>(k: K): Array<Sent<K>> {
  return world.ports.flatMap((p) => p.sent).filter((m): m is Sent<K> => m.k === k);
}
export const last = <K extends Kind>(k: K): Sent<K> | undefined => posted(k).at(-1);
export const forgetPosted = (): void => {
  for (const p of world.ports) p.sent.length = 0;
};

export const init = (over: Record<string, unknown> = {}): Record<string, unknown> => ({
  k: 'init',
  instructions: null,
  delivered: {},
  expect: null,
  reported: {},
  turns: {},
  mode: 'every',
  chosen: [],
  collapse: false,
  skipCard: false,
  ...over,
});

function keyEnter(): KeyboardEvent {
  return new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
}

/** The user writes `text` and presses Enter. */
export async function userEnter(text: string): Promise<void> {
  box().value = text;
  const e = keyEnter();
  byUser.add(e);
  box().dispatchEvent(e);
  await tick(500);
}

/** A script of the page writes `text` and makes up an Enter. */
export async function pageEnter(text: string): Promise<void> {
  box().value = text;
  box().dispatchEvent(keyEnter());
  await tick(500);
}

const chipRoot = (): ShadowRoot | undefined => world.roots.find((r) => r.querySelector('.chip .word') !== null);
export const chipWord = (): string | null => chipRoot()?.querySelector('.word')?.textContent ?? null;
export const chipLine = (): string | null => chipRoot()?.querySelector('.live:not([hidden])')?.textContent ?? null;
export const chipShown = (): boolean => chipRoot()?.host.isConnected === true;

/** The user clicks the part `selector` of the chip. */
export function userClick(selector: '.open' | '.stop'): void {
  const e = new MouseEvent('click', { bubbles: true, cancelable: true, button: 0 });
  byUser.add(e);
  chipRoot()?.querySelector(selector)?.dispatchEvent(e);
}

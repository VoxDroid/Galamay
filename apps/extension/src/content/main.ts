/**
 * Content script entry. Runs only on pages listed by a provider's match
 * patterns, in the browser's isolated world, top frame only.
 *
 * Talks to the background worker over one `chrome.runtime` port. Page
 * scripts cannot reach that port: the manifest declares no
 * `externally_connectable` web pages, and nothing here listens to
 * `window.postMessage` or custom DOM events.
 */
import { PROVIDERS } from '#providers';
import { providerForOrigin, type ProviderSpec } from '../providers/spec.ts';
import { ChatAdapter } from './adapter.ts';
import { Engagement } from './engage.ts';
import { CONTENT_PORT, NOT_IN_USE, OPEN_PANEL, PAGE_FILE_HELD, SWITCHED_OFF, notTyped, parseBgToContent, type BgToContent, type ContentToBg } from '../shared/internal.ts';
import { StatusChip } from './chip.ts';
import { greet } from './greet.ts';
import { ModelWatch } from './model.ts';
import { TITLE_LOOK_MS, TitleWatch } from './title.ts';
import { CHIP_FONT_PATH, CHIP_MARK_PATHS } from '../shared/assets.ts';
import { keepNewest } from '../shared/keep-newest.ts';
import { REPLY_MAX_CHARS, type AdapterState, type SiteMode } from '../shared/protocol.ts';

/** How often the page looks at whether its tab is in the background and at the site's mode (a change of the tab's visibility is looked at at once). */
const PAGE_LOOK_MS = 2000;
import { ATTACH_WORDS } from '../background/attachments.ts';
import { pageTitle } from '../shared/client.ts';
import { Holds, attachRefusal } from './hold.ts';
import { CapRetry } from './cap-retry.ts';
import { PROBE_SELF_DELAY_MS, answerFrom } from '../shared/probe.ts';
import { setLanguage } from '../generated/i18n/tr.ts';

type SendOutcome = { ok: true } | { ok: false; error: string };

function extensionAlive(): boolean {
  try {
    return typeof chrome !== 'undefined' && typeof chrome.runtime.id === 'string';
  } catch {
    return false;
  }
}

function run(spec: ProviderSpec): void {
  let port: chrome.runtime.Port | null = null;
  let retryMs = 100;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  const outbox: ContentToBg[] = [];
  /** Messages dropped from a full outbox since the last hello; the worker is told. */
  let lost = 0;
  /** Send keys being typed now. */
  const typing = new Set<string>();
  /** Those of them that were pressed in a background tab and wait for it to be shown. */
  const parked = new Set<string>();
  /** Files of a send, by its key, until its send_text comes. */
  const pendingFiles = new Map<string, Array<File | undefined>>();
  const fileOf = (name: string, mime: string, b64: string): File | undefined => {
    try {
      const bin = atob(b64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      return new File([bytes], name, { type: mime });
    } catch {
      return undefined;
    }
  };
  /** Send key -> result, for this page's lifetime. */
  const results = new Map<string, SendOutcome>();
  /** At most one held send per task: a newer one takes its place. */
  const holds = new Holds();
  const markUrls = { x1: chrome.runtime.getURL(CHIP_MARK_PATHS.x1), x2: chrome.runtime.getURL(CHIP_MARK_PATHS.x2) };
  const titleNames = [spec.name, ...(spec.titleNames ?? [])];
  const titleRules = { noTitle: spec.noTitle, noTitlePattern: spec.noTitlePattern, titleTail: spec.titleTail };
  const titles = new TitleWatch();
  const models = new ModelWatch(Date.now());
  // Firefox opens its sidebar only from its own button: the chip says so there.
  const opensPanel = !markUrls.x1.startsWith('moz-extension:');
  const openPanel = (): void => {
    try {
      // With the message goes the click the browser asks for before it opens the panel.
      void chrome.runtime.sendMessage(OPEN_PANEL).catch(() => undefined);
    } catch {
      // The extension was reloaded or removed under this page.
    }
  };
  const chip = new StatusChip(window, {
    fontUrl: chrome.runtime.getURL(CHIP_FONT_PATH),
    markUrls,
    top: spec.chipTop,
    avoid: () => adapter.underChip(),
    onOpen: opensPanel ? openPanel : undefined,
    onStop: () => post({ k: 'stop' }),
  });
  /**
   * What the page reported before the background said whether Galamay is
   * used here (its `init`): passed on if it is, dropped if not. Nothing the
   * user does in a chat Galamay is not used in is reported.
   */
  let told = false;
  const early: ContentToBg[] = [];
  function report(m: ContentToBg): void {
    if (told) {
      post(m);
    } else if (early.length < 100) {
      early.push(m);
      adapter.note(`report_held kind=${m.k} why=before_init`);
    } else {
      adapter.note(`report_dropped kind=${m.k} why=early_full`);
    }
  }

  /**
   * The site probe (src/shared/probe.ts): the adapter looks at the page and
   * counts what it finds. Only the background and the panel hear of it, as
   * numbers and a verdict, never page text; nothing is sent to the app from
   * here. `rid` names the background's request, null for the page's own.
   * `trace`: the request asked for the adapter's trace too (fixed words and
   * numbers, never page content; see trace.ts).
   */
  function runProbe(rid: string | null, trace = false): void {
    const a = answerFrom(adapter.probe());
    post({ k: 'probe_result', rid, ok: a.ok, checks: a.checks, busy: a.busy, composerChars: a.composerChars, ...(trace ? { trace: adapter.traceList() } : {}) });
  }
  /** The page looks at itself: once, shortly after it starts, and again when a send or a read fails. At most one look in 5 s. */
  let lastSelfProbe = Number.NEGATIVE_INFINITY;
  function probeSelf(): void {
    const now = Date.now();
    // Not one of the site's chat pages: nothing is expected there.
    if (now - lastSelfProbe < 5000 || !adapter.onRoute()) return;
    lastSelfProbe = now;
    runProbe(null);
  }
  /** The page moved from elsewhere on the site to a chat page: it looks at itself once it has drawn. */
  let wasOnRoute = true;
  function routeChecked(): void {
    const on = adapter.onRoute();
    if (on && !wasOnRoute) setTimeout(probeSelf, PROBE_SELF_DELAY_MS);
    wasOnRoute = on;
  }

  /**
   * The page's state as shown: while Galamay waits to type its last message again after a short speed limit of the
   * site (`cap-retry.ts`), the limit is not shown as needing the user; the chip and the panel say it is waiting.
   */
  const shownState = (state: AdapterState): AdapterState => (cap.holding() && state === 'message_cap' ? 'busy' : state);

  const adapter = new ChatAdapter(spec, window, {
    onState: (state) => {
      cap.state(state);
      const shown = shownState(state);
      chip.siteState(shown);
      post({ k: 'state', ...adapter.told(), state: shown, problems: adapter.problems(), notes: adapter.notes() });
      routeChecked();
      // A page that cannot be read, or a reply that stopped moving.
      if (state === 'error' || state === 'needs_user') probeSelf();
    },
    onChatChanged: (previous, next, carried) => {
      cap.forget();
      chip.siteState(shownState(adapter.state()));
      post({ k: 'state', ...adapter.told(), state: shownState(adapter.state()), problems: adapter.problems(), notes: adapter.notes() });
      routeChecked();
      // The title on the page is the new chat's: told again once it holds.
      titles.reset();
      // A new chat that only got its id keeps its model.
      if (!carried) models.reset(Date.now());
      engage.chatChanged(previous, next, carried);
    },
    onUserMessage: (text, turn, own) => {
      // The user spoke: what Galamay sent last is no longer the last word in the chat.
      // A message the app sent by itself is not the user speaking.
      if (own !== true) cap.forget();
      report({ k: 'user_message', ...adapter.told(), text, turn, ...(own === true ? { own } : {}) });
    },
    onExpect: (turn) => report({ k: 'expect', ...adapter.told(), turn }),
    // A reply over the limit is not carried further than this page: only its length is.
    onDone: (reply) => {
      // A reply came for the last message: it went through, and is never typed again.
      cap.replyCame();
      report({
        k: 'assistant_done',
        ...adapter.told(),
        turn: reply.turn,
        text: reply.text.length > REPLY_MAX_CHARS ? null : reply.text,
        chars: reply.text.length,
        complete: reply.complete,
        ...(reply.again === true ? { again: true } : {}),
      });
    },
    onPageFile: (waiting) => {
      chip.fileWaiting(waiting);
      post({ k: 'page_file', waiting });
    },
    onUnreadCode: (turn) => {
      cap.replyCame();
      report({ k: 'reply_unread', ...adapter.told(), turn });
    },
    onInstructionsDelivered: (record) => report({ k: 'instructions_delivered', chatId: record.chatId, hash: record.hash }),
    // The chat judged to be another one: the record that the block went into it is taken back.
    onSendParked: (key, on) => {
      if (on) parked.add(key);
      else parked.delete(key);
      post({ k: 'parked', key, on });
    },
    onUserSendFailed: (reason) => {
      report({ k: 'send_blocked', reason });
      probeSelf();
    },
  }, { markUrls });

  /** A short speed limit of the site (`states.messageCapText.retry`): Galamay's last message is typed again after a wait. */
  const cap = new CapRetry(adapter, {
    waiting: (w) => {
      post({ k: 'resend', at: w?.at ?? null, attempt: w?.attempt ?? 0, of: w?.of ?? 1 });
      // The page's own state shows again when the wait is over.
      chip.siteState(shownState(adapter.state()));
      post({ k: 'state', ...adapter.told(), state: shownState(adapter.state()), problems: adapter.problems(), notes: adapter.notes() });
    },
  });

  const engaged = {
    setActive: (on: boolean): void => adapter.setActive(on),
    // Not an id that is still being judged: that chat may be another one, which nobody chose.
    chatId: (): string | null => adapter.told().chatId,
    sayOff: (words: string): void => {
      adapter.offError = words;
    },
  };
  const engage = new Engagement(engaged, window, (on, chatId, remember) => post({ k: 'in_use', on, chatId, remember }));

  function post(m: ContentToBg): void {
    if (port === null) {
      // The oldest go once more than 500 wait.
      for (const gone of outbox.splice(0, outbox.length - 500)) {
        adapter.note(`report_dropped kind=${gone.k} why=outbox_full`);
        lost++;
      }
      outbox.push(m);
      connect();
      return;
    }
    try {
      port.postMessage(m);
    } catch {
      outbox.push(m);
      port = null;
      scheduleConnect();
    }
  }

  // The conversation's title, from the page's own title without the site's name; told once it has
  // held still for 1.5 s (src/content/title.ts). The background passes it on only for a chat Galamay is used in.
  setInterval(() => {
    // While the id is being judged the title may be another chat's; it is told once that is over.
    if (adapter.told().chatId !== adapter.chatId()) return;
    // No chat id in the address: a new chat, with no title yet whatever the page is called (src/shared/client.ts).
    const title = titles.look(pageTitle(document.title, titleNames, titleRules, spec.chatIdPattern !== undefined, adapter.chatId()), Date.now());
    if (title !== null) post({ k: 'title', title });
  }, TITLE_LOOK_MS);

  // Whether the tab is in the background, the site's mode and the model's name (src/content/model.ts), told to the background when one changes.
  let pageSent: { hidden: boolean; mode: SiteMode | null; model: string | null } | null = null;
  function lookPage(): void {
    // While the id is being judged, the mode and the model may be another chat's: what was told last stays.
    const sure = adapter.told().chatId === adapter.chatId();
    const now = {
      hidden: adapter.isHidden(),
      mode: sure ? adapter.pageMode() : (pageSent?.mode ?? null),
      model: sure ? models.look(adapter.modelName(), Date.now()) : (pageSent?.model ?? null),
    };
    if (pageSent !== null && pageSent.hidden === now.hidden && pageSent.mode === now.mode && pageSent.model === now.model) return;
    pageSent = now;
    post({ k: 'page', ...now });
  }
  setInterval(() => {
    lookPage();
    if (!adapter.isHidden()) chip.keepClear();
  }, PAGE_LOOK_MS);
  document.addEventListener('visibilitychange', lookPage);

  function onMessage(raw: unknown): void {
    const m: BgToContent | null = parseBgToContent(raw);
    if (m === null) return;
    switch (m.k) {
      case 'init': {
        // The background starts every page as new: the title now shown is told again once it holds.
        titles.reset();
        // Off first, so nothing restored is awaited in a chat Galamay is not used in; on last, once restored.
        adapter.setCollapse(m.collapse);
        adapter.setSkipCard(m.skipCard);
        engage.configure(m.mode, m.chosen);
        const active = engage.wanted;
        if (!active) engage.apply();
        adapter.restore(m);
        if (active) engage.apply();
        const held = early.splice(0);
        if (!told) {
          for (const e of held) {
            if (active) post(e);
            else adapter.note(`report_dropped kind=${e.k} why=not_in_use`);
          }
        }
        told = true;
        break;
      }
      case 'mode':
        // Every chat, only when the user asks, or off: from the side panel, for every site or for this one.
        engage.setMode(m.mode);
        break;
      case 'use':
        engage.use(m.on);
        break;
      case 'chosen':
        engage.setChosen(m.ids);
        break;
      case 'collapse':
        adapter.setCollapse(m.on);
        break;
      case 'skip_card':
        adapter.setSkipCard(m.on);
        break;
      case 'instructions':
        adapter.holdInstructions(m.text);
        break;
      case 'language':
        // The chips drawn already are written again in it. What the AI reads stays English.
        setLanguage(m.code, m.texts);
        chip.redraw();
        adapter.redraw();
        break;
      case 'prompts':
        adapter.setPrompts(m.list);
        break;
      case 'insert':
        void adapter.insertPrompt(m.prompt).then((ok) => {
          if (!ok) post({ k: 'insert_failed' });
        });
        break;
      case 'again': {
        // Only where Galamay works: anywhere else nothing is added to a message.
        if (!engage.wanted) break;
        const chat = adapter.instructionsAgain();
        if (chat !== null) report({ k: 'instructions_again', chatId: chat });
        break;
      }
      case 'turns':
        adapter.turnsUsed(m.turns);
        break;
      case 'file': {
        // Kept only for the send_text that follows; a few sends at most wait at once.
        const list = pendingFiles.get(m.key) ?? [];
        list[m.index] = fileOf(m.name, m.mime, m.b64);
        pendingFiles.set(m.key, list);
        keepNewest(pendingFiles, 4);
        break;
      }
      case 'file_gone':
        adapter.pageFileGone();
        break;
      case 'attach': {
        const { rid } = m;
        const refusal = attachRefusal(typing.size, cap.holding());
        if (refusal !== null) {
          post({ k: 'attach_result', rid, error: refusal });
          break;
        }
        const file = new File([m.text], m.name, { type: 'text/plain' });
        void adapter.attachForUser([file]).then(
          (error) => post({ k: 'attach_result', rid, error }),
          () => post({ k: 'attach_result', rid, error: ATTACH_WORDS.page }),
        );
        break;
      }
      case 'send_text': {
        const { rid, key } = m;
        // The conversation it is for: it may wait here for a free chat, and the user may open another one meanwhile.
        const session = m.session ?? adapter.conv().session;
        // The background never sends a key twice; this page refuses to type one twice anyway.
        if (typing.has(key)) return;
        const earlier = results.get(key);
        if (earlier) {
          post({ k: 'delivery', rid, key, ...earlier });
          return;
        }
        typing.add(key);
        // `Array.from`: a file that never came is a hole in the list, which `some` would step over.
        const files = Array.from(pendingFiles.get(key) ?? []);
        pendingFiles.delete(key);
        if (files.length !== (m.files ?? 0) || files.some((f) => f === undefined)) {
          // Not every file arrived: nothing is typed.
          typing.delete(key);
          post({ k: 'delivery', rid, key, ok: false, error: ATTACH_WORDS.page });
          return;
        }
        const ready = files.filter((f) => f !== undefined);
        // A busy chat (the AI replying, text in the message box): held a few seconds, else `chat_busy` and the app sends it again.
        void holds.deliver(m.task ?? key, key, {
          send: () => adapter.send(m.text, key, ready, false, session),
          isFree: () => adapter.isFree(),
          held: (on) => post({ k: 'held', key, on }),
        }).then((r) => {
          typing.delete(key);
          const result: SendOutcome = r.ok ? { ok: true } : { ok: false, error: r.error };
          // Only results that may have typed are final; the others may be retried.
          if (r.ok || !notTyped(r.error)) {
            results.set(key, result);
            keepNewest(results, 200);
          }
          post({ k: 'delivery', rid, key, ...result });
          // The site may refuse it for a speed limit: then it is typed again after a wait.
          if (r.ok) cap.sent({ text: m.text, key, files: ready });
          // A send that failed for a reason on the page, not because Galamay is off or the chat is busy.
          if (!r.ok && r.error !== SWITCHED_OFF && r.error !== NOT_IN_USE && r.error !== 'chat_busy' && r.error !== 'chat_changed') probeSelf();
        });
        break;
      }
      case 'stop_reply':
        // Results still held for a free chat, or to be typed again after a speed limit, are not typed any more.
        holds.letGo();
        cap.forget();
        adapter.stop();
        break;
      case 'chip':
        // The adapter's state is read again: it may have been the same since before the chip had a word.
        chip.siteState(shownState(adapter.state()));
        chip.show(m.word, m.count ?? null, m.need ?? null);
        break;
      case 'activity':
        chip.activity(m.a);
        break;
      case 'send_typed':
        adapter.sendTyped();
        break;
      case 'probe':
        runProbe(m.rid, m.trace === true);
        break;
      case 'set_mode': {
        // The site's own mode switch, and nothing else; the page's mode is read again after it.
        const { rid } = m;
        void adapter.setMode(m.mode, m.anyChat).then((result) => {
          post({ k: 'mode_result', rid, result, mode: adapter.pageMode() });
          lookPage();
        });
        break;
      }
      case 'say': {
        // The app's message as the user: never held, never a result, no record of a send of Galamay's.
        const { rid } = m;
        void adapter.say(m.text, m.conv, m.now === true).then((r) => {
          post(r.ok ? { k: 'say_result', rid, ok: true } : { k: 'say_result', rid, ok: false, error: r.error.slice(0, 500) });
          // A message that failed for a reason on the page, not because Galamay is off or the chat is busy.
          if (!r.ok && r.error !== 'chat_changed' && r.error !== SWITCHED_OFF && r.error !== NOT_IN_USE && r.error !== 'chat_busy' && r.error !== PAGE_FILE_HELD) probeSelf();
        });
        break;
      }
    }
  }

  /** Sends this page is typing, or has finished but not yet reported. */
  function inflight(): string[] {
    const keys = new Set(typing);
    for (const m of outbox) if (m.k === 'delivery') keys.add(m.key);
    return [...keys].slice(0, 1000);
  }

  function scheduleConnect(): void {
    if (retryTimer !== null) return;
    retryTimer = setTimeout(() => {
      retryTimer = null;
      connect();
    }, retryMs);
    retryMs = Math.min(retryMs * 2, 5000);
  }

  function connect(): void {
    if (port !== null) return;
    if (!extensionAlive()) {
      // The extension was reloaded or removed: this copy of the script is orphaned.
      adapter.dispose();
      cap.dispose();
      engage.dispose();
      chip.extensionGone();
      return;
    }
    let p: chrome.runtime.Port;
    try {
      p = chrome.runtime.connect({ name: CONTENT_PORT });
    } catch {
      scheduleConnect();
      return;
    }
    port = p;
    p.onMessage.addListener(onMessage);
    p.onDisconnect.addListener(() => {
      if (chrome.runtime.lastError) {
        // Expected when the worker restarts or the extension reloads.
      }
      if (port === p) port = null;
      scheduleConnect();
    });
    try {
      const hello: ContentToBg = {
        k: 'hello',
        ...adapter.told(),
        state: shownState(adapter.state()),
        problems: adapter.problems(),
        notes: adapter.notes(),
        inflight: inflight(),
        lost,
      };
      greet(p, hello, adapter.pageFileWaiting());
      lost = 0;
      // A background worker that was started again knows nothing of a send that waits for the tab to be shown.
      for (const key of parked) p.postMessage({ k: 'parked', key, on: true } satisfies ContentToBg);
      // Off the list only once it is posted: one that fails goes with the next port.
      for (let m = outbox[0]; m !== undefined && port === p; m = outbox[0]) {
        p.postMessage(m);
        outbox.shift();
      }
      retryMs = 100;
    } catch {
      if (port === p) port = null;
      scheduleConnect();
    }
  }

  adapter.start();
  wasOnRoute = adapter.onRoute();
  connect();
  setTimeout(probeSelf, PROBE_SELF_DELAY_MS);
  window.addEventListener('pageshow', () => connect());
}

const spec = window.top === window ? providerForOrigin(PROVIDERS, location.origin) : null;
if (spec) run(spec);

/**
 * Background service worker: owns the link to the desktop engine, routes
 * engine messages to chat tabs and side panels, and keeps task state.
 *
 * It makes no decisions. Everything the engine sends is validated, and every
 * port that connects is checked: content scripts only from provider origins
 * in a top frame, panels only from the extension's own pages.
 */
import { ATTACH_WORDS, AttachError, fetchAll, type AskPart, type Part } from './attachments.ts';
import { PACING_SPREAD, Pacer, pacingFor, pacingMs } from './pacing.ts';
import { PROVIDERS, BUILD_KIND } from '#providers';
import { AppCopy } from './app-copy.ts';
import { keepNewest } from '../shared/keep-newest.ts';
import { siteList } from '../shared/sites.ts';
import { linkNeedsPairing } from '../shared/link-need.ts';
import { LinkClient, type LinkStatus, type PairingStore, type SessionMessage, type SocketLike } from './link.ts';
import {
  CONTENT_PORT,
  GALAMAY_MARKER,
  GONE_WORDS,
  PANEL_PORT,
  NOT_IN_USE,
  OPEN_PANEL,
  SWITCHED_OFF,
  activeOn,
  newerFirst,
  taskActive,
  chatKey,
  mayLowerMode,
  modeOn,
  parseContentMessage,
  parsePanelMessage,
  cutUnits,
  PAGE_MODE_WORDS,
  type AppSettings,
  type ApprovalView,
  type BgToContent,
  type BgToPanel,
  type ChipNeed,
  type ChipWord,
  type ContentToBg,
  type Conv,
  type PanelToBg,
  type Snapshot,
  type TaskView,
} from '../shared/internal.ts';
import { browserAccess } from '../shared/page-access.ts';
import { AccessKeeper } from './access-keeper.ts';
import { PageAttaches } from './page-attach.ts';
import { pageActivity, type Activity } from '../shared/activity.ts';
import { UNKNOWN_PROVIDER, mergeTrace } from '../shared/probe.ts';
import { ProbeRouter, TabTraces } from './probes.ts';
import { joinNotes } from '../content/instructions.ts';
import { promptLine } from '../shared/prompts.ts';
import { shortId } from '../content/trace.ts';
import { Announcer } from './announce.ts';
import { REPLY_MAX_CHARS, type SiteMode, type ApprovalMode, type Attachment, type DecidedCall, type SavedPrompt } from '../shared/protocol.ts';
import { storagePairing } from './pairing-store.ts';
import {
  NOT_WAITING_WORDS,
  PREVIEW_CHANGED_WORDS,
  TURN_USED_WORDS,
  appErrorWords,
  modeErrorWords,
  partRefusedWords,
  sendBlockedWords,
  taskErrorWords,
  type TaskRequest,
} from '../shared/app-error-words.ts';
import { providerForOrigin, type ProviderSpec } from '../providers/spec.ts';
import { PATHS } from '../manifest.ts';
import { browserApi } from '../shared/browser.ts';
import {
  addNotice,
  noteModel,
  applyApproval,
  applyCards,
  applyTaskState,
  applyUndoReport,
  canDecide,
  chipWord,
  chipCount,
  tabActivity,
  clearTaskError,
  decisionParts,
  durablePart,
  emptyState,
  markSent,
  notTyped,
  noteTurn,
  setChosen,
  pruneSendLog,
  panelTasks,
  recordDelivered,
  reviveDurable,
  reviveState,
  sendKey,
  sessionPart,
  settleAfterRestart,
  settleUnconfirmed,
  takeBackSent,
  wireChat,
  badgeText,
  waitingAnswers,
  type PersistedState,
  type TabRecord,
} from './state.ts';
import { en, trMark, type Catalog, type Key } from '../generated/i18n/tr.ts';
import { contentTexts, LANGUAGE_KEY, wantedLanguage } from '../shared/language.ts';

const STATE_KEY = 'galamay.state';
/** In `chrome.storage.local`: what must outlive a browser restart (see `durablePart`). */
const DURABLE_KEY = 'galamay.durable';
/**
 * In `chrome.storage.session`: set once this browser session has settled the
 * sends left from before. Missing after a browser restart and after the
 * extension was reloaded or updated: no page from before types anything then.
 */
const BOOT_KEY = 'galamay.boot';
/** Task states in which a task goes on. */
const OPEN_STATES: readonly string[] = ['running', 'waiting_approval', 'paused'];
const WAKE_ALARM = 'galamay.wake';
const CLOSE_GRACE_MS = 4000;
/** Said in the side panel after "Not passed on." (see `CodeBlockRule.redrawn`). */
const UNREAD_CODE_NOTICE = trMark("A code block in the AI's reply could not be read whole, so nothing in the reply was run. Ask the AI to send it again.");

const log = (msg: string): void => console.info(`[galamay] ${msg}`);

/**
 * Development builds only: counts that tests read to measure how the panel
 * keeps up with a long task. Off until a test turns `on`, so measuring costs
 * nothing otherwise. Production builds have none of it.
 */
interface Trace {
  on: boolean;
  /** task -> its last task state, and when this worker applied it. */
  states: Record<string, { state: string; at: number }>;
  engineMessages: number;
  snapshots: number;
  snapshotChars: number;
  maxSnapshotChars: number;
  snapshotMs: number;
  saves: number;
  saveChars: number;
  maxSaveChars: number;
  /** When the last write of the state to storage finished. */
  lastSaveAt: number;
}
const trace: Trace | null =
  BUILD_KIND === 'development'
    ? { on: false, states: {}, engineMessages: 0, snapshots: 0, snapshotChars: 0, maxSnapshotChars: 0, snapshotMs: 0, saves: 0, saveChars: 0, maxSaveChars: 0, lastSaveAt: 0 }
    : null;
if (trace) (globalThis as unknown as { galamayTrace: Trace }).galamayTrace = trace;

// ---- state -------------------------------------------------------------------

let state: PersistedState = emptyState();
let linkStatus: LinkStatus = { kind: 'connecting' };
/** The last try that did not reach the app, shown while it is looked for again, so the line does not blink between tries. */
let lastFailure: LinkStatus | null = null;
/** Since when there is no session with the app; null while there is one. */
let awaySince: number | null = Date.now();
let lastError: string | null = null;
let dropped = 0;
/**
 * The app's approval mode, from its newest `mode` of this session; null
 * until the first one (docs/protocol.md section 7, "Approval modes"). In
 * memory only: the mode is the app's, and the app says it first after each
 * `welcome`. `modeAsked`: the id of a `set_mode` not answered yet.
 */
let approvalMode: ApprovalMode | null = null;
/** The app's attachment settings in this session (`settings`). */
let appSettings: AppSettings | null = null;
/** The language of the chips, with their texts; null until it was read. */
let chipLanguage: { code: string; texts: Catalog } | null = null;

/** Reads the language to show and gives it to every chat page when it changed. */
async function readLanguage(): Promise<void> {
  const code = await wantedLanguage();
  if (chipLanguage?.code === code) return;
  const first = chipLanguage === null;
  chipLanguage = { code, texts: await contentTexts(code) };
  if (first && code === 'en') return;
  for (const tab of contentPorts.keys()) toTab(tab, { k: 'language', ...chipLanguage });
}
void readLanguage();
/** The user's saved prompts, from the newest `settings`; null until the first one. Kept while the app is away. */
let prompts: SavedPrompt[] | null = null;

/** `get_attachment` asked and not answered yet, by its id. */
const partWaiters = new Map<string, { task: string; attachment: string; offset: number; done: (p: Part) => void; fail: (e: Error) => void }>();

/** Asks the app for the parts of a task's files, one at a time, each within 20 s. */
function askPart(task: string): AskPart {
  return (attachment, offset) =>
    new Promise<Part>((resolve, reject) => {
      const id = link.send({ type: 'get_attachment', task, attachment, offset });
      if (id === null) {
        reject(new AttachError(ATTACH_WORDS.fetch));
        return;
      }
      const timer = setTimeout(() => {
        partWaiters.delete(id);
        reject(new AttachError(ATTACH_WORDS.fetch));
      }, 20_000);
      partWaiters.set(id, {
        task,
        attachment,
        offset,
        done: (p) => {
          clearTimeout(timer);
          resolve(p);
        },
        fail: (e) => {
          clearTimeout(timer);
          reject(e);
        },
      });
    });
}
let modeAsked: string | null = null;
let modeNote: string | null = null;

const contentPorts = new Map<number, chrome.runtime.Port>();
const panelPorts = new Set<chrome.runtime.Port>();
const closeTimers = new Map<number, ReturnType<typeof setTimeout>>();
/** What the engine was told of each tab: its chat, state and title (see announce.ts). */
const announcer = new Announcer({
  generation: () => link.sessionGeneration,
  send: (msg) => {
    const id = link.send(msg);
    if (msg.type === 'chat_ready') {
      sentForTab(id, msg.tab);
      // Only when it went out: a tab told again later is not noted twice.
      if (id !== null) bgTrace.add(msg.tab, `bg chat_ready chat=${shortId(msg.chat)} state=${msg.state}`);
    }
    return id;
  },
  active: (tab) => activeIn(tab),
  providerName: (provider) => PROVIDERS.find((p) => p.id === provider)?.name,
  canAttach: (provider) => PROVIDERS.find((p) => p.id === provider)?.attach !== 'none',
});
/** Send key -> engine requests waiting for its `delivery` (with the link session they came on). */
const waiting = new Map<string, Array<{ engineId: string; gen: number }>>();
/** tab -> the chip message last sent to it, as JSON. */
const chips = new Map<number, string>();
/** `stop_process` sent and not refused yet, by its id: which tab asked and for which program. */
const processStops = new Map<string, { tab: number; chat: string; process: string }>();
/** tab -> the activity last sent to it, as JSON. */
const activities = new Map<number, string>();
/** tab -> send keys being typed there now. */
const typingIn = new Map<number, Set<string>>();
/** tab -> send keys held there until the chat is free. */
const heldIn = new Map<number, Set<string>>();
/** tab -> send keys pressed there while the tab was in the background, not yet seen sent. */
const parkedIn = new Map<number, Set<string>>();
/** tab -> the page waits to type Galamay's last message again after a short speed limit of the site. */
const resendIn = new Map<number, { at: number; attempt: number; of: number }>();
/** `task/card` -> when the card was first seen running. */
const runningSince = new Map<string, number>();
/** What Galamay is doing for the tab's chat now; the seconds of a running call tick where the line is shown. */
function activityOf(tab: number): Activity | null {
  if (!activeIn(tab)) return null;
  return tabActivity(state, tab, confirmed(), { typing: (typingIn.get(tab)?.size ?? 0) > 0, held: (heldIn.get(tab)?.size ?? 0) > 0, at: Date.now(), resend: resendIn.get(tab) }, runningSince);
}

function markSend(map: Map<number, Set<string>>, tab: number, key: string, on: boolean): void {
  const set = map.get(tab) ?? new Set<string>();
  if (on) set.add(key);
  else set.delete(key);
  if (set.size > 0) map.set(tab, set);
  else map.delete(tab);
}
/** How long the chip says `not sent` after a user's message was held back. */
const NOT_SENT_CHIP_MS = 15_000;
/** How long the app is away before the chip says so: a link that comes back at once is not worth a word. */
const AWAY_CHIP_MS = 3_000;
/** The least time between two looks for the app that opening a chat page starts. */
const LOOK_GAP_MS = 2_000;
let lookedAt = 0;
/** tab -> until when its chip says `not sent`. Not kept across a worker restart: the notice in the panel stays. */
const notSentUntil = new Map<number, number>();
/**
 * Ids of messages we sent that may get an `error` or a report back, with
 * what they asked. A decision keeps the approval as it was when it was sent,
 * so a refusal can take the answer back.
 */
interface Request {
  task: string;
  what: TaskRequest;
  /** `part`: the answer went as two messages (see `decisionParts`) and this is one of them. */
  decision?: { calls: DecidedCall[]; approval: ApprovalView; part?: boolean };
}
const requests = new Map<string, Request>();
/** Id of an `assistant_done` sent -> its tab, so a `turn_used` answer is shown in that tab's panel. */
const replies = new Map<string, number>();
/** Id of a message sent for a tab (`user_message`, `chat_ready`, `assistant_done`) -> the tab, so an error the app answers with goes into that tab's trace. */
const sentFor = new Map<string, number>();
/** What the background did with each tab's messages, for a probe that asks for the trace (see probes.ts). */
const bgTrace = new TabTraces();

/** Notes a message sent for `tab` (its id, null when it was not sent now). */
function sentForTab(id: string | null, tab: number): string | null {
  if (id !== null) {
    sentFor.set(id, tab);
    keepNewest(sentFor, 300);
  }
  return id;
}
function track(id: string, r: Request): void {
  requests.set(id, r);
  keepNewest(requests, 500);
}

const count = (n: number): string => n.toLocaleString('en');

function notify(tab: number | null, kind: Parameters<typeof addNotice>[2], text: string): void {
  addNotice(state, tab, kind, text, Date.now());
  log(`notice: ${text}`);
  changed();
}

/** What the user is told of an outgoing message that was dropped: after too long a wait, or for its size. */
function lostWords(type: string): { full: Key; large: Key } {
  switch (type) {
    case 'user_message':
      return {
        full: trMark('A message you wrote in the chat was not passed to the app: too many messages waited while the app was away.'),
        large: trMark('A message you wrote in the chat was too large to pass to the app and was not sent.'),
      };
    case 'assistant_done':
      return {
        full: trMark('A reply from the AI was not passed to the app: too many messages waited while the app was away.'),
        large: trMark('A reply from the AI was too large to pass to the app and was not sent.'),
      };
    case 'decision':
      return {
        full: trMark('Your answer to a request was not passed to the app: too many messages waited while the app was away.'),
        large: trMark('Your answer to a request was too large to pass to the app and was not sent.'),
      };
    case 'stop':
      return {
        full: trMark('Your stop was not passed to the app: too many messages waited while the app was away.'),
        large: trMark('Your stop was too large to pass to the app and was not sent.'),
      };
    default:
      return {
        full: trMark('A message was not passed to the app: too many messages waited while the app was away.'),
        large: trMark('A message was too large to pass to the app and was not sent.'),
      };
  }
}

/** The last write of the durable part; writes finish in the order they were made. */
let lastDurable: Promise<boolean> = Promise.resolve(true);
/** The durable part changed since it was last written. */
let durableDirty = false;

/**
 * Writes the durable part (send records, chat aliases, turns) to
 * `chrome.storage.local` now. Resolves false when the write failed: a send
 * whose record could not be stored is not typed.
 */
function storeDurable(): Promise<boolean> {
  durableDirty = false;
  const data = durablePart(state);
  lastDurable = lastDurable.then(() =>
    chrome.storage.local.set({ [DURABLE_KEY]: data }).then(
      () => true,
      (e: unknown) => {
        durableDirty = true;
        log(`could not store the send records: ${String(e)}`);
        return false;
      },
    ),
  );
  return lastDurable;
}

const ready: Promise<void> = (async () => {
  try {
    await chrome.storage.session.setAccessLevel({ accessLevel: 'TRUSTED_CONTEXTS' });
  } catch {
    // older browsers: session storage is trusted-only by default anyway
  }
  let boot = true;
  try {
    const got = await chrome.storage.session.get([STATE_KEY, BOOT_KEY]);
    state = reviveState(got[STATE_KEY]);
    boot = got[BOOT_KEY] === undefined;
  } catch (e) {
    log(`could not restore state: ${String(e)}`);
  }
  try {
    const got = await chrome.storage.local.get(DURABLE_KEY);
    reviveDurable(state, got[DURABLE_KEY]);
  } catch (e) {
    log(`could not read the send records: ${String(e)}`);
  }
  if (boot) {
    // A new browser session, or the extension was reloaded: the pages that typed are gone.
    if (settleAfterRestart(state, Date.now())) log('sends left pending before the restart are settled as possibly sent');
    durableDirty = true;
    if (await storeDurable()) {
      await chrome.storage.session.set({ [BOOT_KEY]: Date.now() }).catch((e: unknown) => log(`could not mark the start: ${String(e)}`));
    }
  }
  // Tabs closed while the worker was not running.
  for (const key of Object.keys(state.tabs)) {
    const tab = Number(key);
    try {
      await chrome.tabs.get(tab);
    } catch {
      delete state.tabs[key];
    }
  }
})();

/**
 * Runs `fn` soon after a call: right away when it last ran at least `gapMs`
 * ago, otherwise once that much time has passed. Calls in between share
 * that one run, which sees everything they changed. A long task sends many
 * messages a second; writing the state and drawing the panel for each of
 * them made both fall far behind.
 */
function coalesced(gapMs: number, fn: () => void): () => void {
  let last = Number.NEGATIVE_INFINITY;
  let timer: ReturnType<typeof setTimeout> | null = null;
  return () => {
    if (timer !== null) return;
    timer = setTimeout(
      () => {
        timer = null;
        last = performance.now();
        fn();
      },
      Math.max(0, last + gapMs - performance.now()),
    );
  };
}

/**
 * The state is written at most every quarter second. What must not be lost
 * to a worker or browser restart is written at once with `storeDurable`: a
 * send record before typing starts, and its result before the app is told
 * it. For the rest the app tells everything again after the next `welcome`.
 */
const SAVE_GAP_MS = 250;

/** The panels are told at most ten times a second. */
const BROADCAST_GAP_MS = 100;

const save = coalesced(SAVE_GAP_MS, () => {
  if (trace?.on) {
    // Sizes are sampled, so measuring does not slow down what it measures.
    if (trace.saves % 25 === 0) {
      const chars = JSON.stringify(state).length;
      trace.saveChars += chars * 25;
      trace.maxSaveChars = Math.max(trace.maxSaveChars, chars);
    }
    trace.saves++;
  }
  if (durableDirty) void storeDurable();
  chrome.storage.session
    .set({ [STATE_KEY]: sessionPart(state) })
    .then(() => {
      if (trace?.on) trace.lastSaveAt = Date.now();
    })
    .catch((e: unknown) => log(`save failed: ${String(e)}`));
});

const broadcast = coalesced(BROADCAST_GAP_MS, () => {
  const started = trace?.on === true ? performance.now() : 0;
  const msg: BgToPanel = { k: 'snapshot', snapshot: snapshot() };
  for (const p of panelPorts) safePost(p, msg);
  if (trace?.on) {
    trace.snapshotMs += performance.now() - started;
    if (trace.snapshots % 25 === 0) {
      const chars = JSON.stringify(msg).length;
      trace.snapshotChars += chars * 25 * panelPorts.size;
      trace.maxSnapshotChars = Math.max(trace.maxSnapshotChars, chars);
    }
    trace.snapshots += panelPorts.size;
  }
  updateChips();
  updateBadge();
});

/** The approval palette of docs/design.md, light: the badge reads the same on every toolbar. */
const BADGE_BG = '#F5E2B3';
const BADGE_FG = '#7A5200';
let badgeShown: string | null = null;

/**
 * The toolbar button shows how many changes wait for an answer, and nothing
 * when none does. `action` needs no permission; the text colour is set only
 * where the browser has it.
 */
function updateBadge(): void {
  const text = badgeText(waitingAnswers(state, confirmed()));
  if (text === badgeShown) return;
  badgeShown = text;
  const action = (chrome as Partial<typeof chrome>).action;
  if (!action) return;
  const fail = (e: unknown): void => log(`badge: ${String(e)}`);
  if (text !== '') {
    action.setBadgeBackgroundColor({ color: BADGE_BG }).catch(fail);
    if (typeof action.setBadgeTextColor === 'function') action.setBadgeTextColor({ color: BADGE_FG }).catch(fail);
  }
  action.setBadgeText({ text }).catch(fail);
}

function changed(): void {
  save();
  broadcast();
  // What kept the newer extension from being loaded may have ended.
  void appCopy.look();
}

/** Looks for the app at once instead of at the next try, when it is away; not more than once in `LOOK_GAP_MS`, however many chat pages open together. */
function lookForApp(): void {
  if (linkStatus.kind !== 'app_not_found' && linkStatus.kind !== 'disconnected') return;
  const now = Date.now();
  if (now - lookedAt < LOOK_GAP_MS) return;
  lookedAt = now;
  void link.reconnectNow();
}

/** Whether Galamay works in this tab: in every chat, or in this one because the user chose it; never on a site switched off. */
function activeIn(tab: number): boolean {
  const t = state.tabs[String(tab)];
  return t === undefined || activeOn(state.settings, t.provider, t.inUse === true);
}

/** The chip's word for a tab: what `chipWord` says, or that a message was held back, or that the app is away. */
function chipWordOf(tab: number, now: number): ChipWord {
  if (activeIn(tab) && (notSentUntil.get(tab) ?? 0) > now) return 'not sent';
  const word = chipWord(state, tab, confirmed());
  // A message sent now goes without Galamay: that comes before how the last task ended.
  const rest = word === 'idle' || word === 'done' || word === 'failed';
  return rest && awaySince !== null && now - awaySince >= AWAY_CHIP_MS ? 'not connected' : word;
}

/** What `not connected` asks of the user besides opening the app, from the link as the panel shows it. */
function chipNeed(): ChipNeed | undefined {
  const seen = linkStatus.kind === 'connecting' && lastFailure !== null ? lastFailure : linkStatus;
  if ((seen.kind === 'app_not_found' || seen.kind === 'disconnected') && seen.found === 'needs_update') return 'update';
  return linkNeedsPairing(seen) || seen.kind === 'pairing' ? 'pair' : undefined;
}

/** Tells each chat tab the one word its status chip shows, when it changes. */
function updateChips(): void {
  const now = Date.now();
  for (const tab of contentPorts.keys()) {
    const word = chipWordOf(tab, now);
    const count = word === 'not connected' || word === 'not sent' ? null : chipCount(state, tab, confirmed());
    const need = word === 'not connected' ? chipNeed() : undefined;
    const chip: BgToContent = { k: 'chip', word, ...(count === null ? {} : { count }), ...(need === undefined ? {} : { need }) };
    const said = JSON.stringify(chip);
    if (chips.get(tab) !== said && toTab(tab, chip)) chips.set(tab, said);
    // Only what the page may show: nothing from the user's computer (see pageActivity).
    const a = pageActivity(activityOf(tab));
    const json = JSON.stringify(a);
    if (activities.get(tab) !== json && toTab(tab, { k: 'activity', a })) activities.set(tab, json);
  }
}

/** Where a new chat of each site is opened, for the buttons of the panel and the pairing page. */
const newChatUrls = new Map(siteList(PROVIDERS).map((s) => [s.id, s.new_chat_url]));

/** The programs of a tab a `stop_process` is out for. */
function stoppingIn(tab: number, chat: string): string[] {
  return [...processStops.values()].filter((s) => s.tab === tab && s.chat === chat).map((s) => s.process);
}

function snapshot(): Snapshot {
  const providerName = (id: string): string => PROVIDERS.find((p) => p.id === id)?.name ?? id;
  return {
    link: linkStatus.kind === 'connecting' && lastFailure !== null ? lastFailure : linkStatus,
    settings: state.settings,
    build: BUILD_KIND,
    providers: PROVIDERS.map((p) => {
      const url = newChatUrls.get(p.id);
      return { id: p.id, name: p.name, attach: p.attach === 'none' ? 'none' : typeof p.attach !== 'string' && p.attach.verified ? 'verified' : 'unconfirmed', ...(url === undefined ? {} : { url }) };
    }),
    tabs: Object.values(state.tabs).map((t) => ({
      tab: t.tab,
      activity: t.live ? activityOf(t.tab) : null,
      provider: t.provider,
      providerName: providerName(t.provider),
      state: t.state,
      live: t.live,
      ...(t.live && t.model !== undefined ? { model: t.model } : {}),
      ...(t.live && pageFiles.has(t.tab) ? { pageFile: true } : {}),
      problems: (t.live ? t.problems : undefined) ?? [],
      notes: (t.live ? t.notes : undefined) ?? [],
      ...(t.live && t.probeFailed === true ? { probeFailed: true } : {}),
      inUse: t.live && t.inUse === true,
      // Only the processes of the chat the tab shows now.
      processes: t.live && t.processes !== undefined && t.processes.chat === t.chat ? { list: t.processes.list, at: t.processes.at } : null,
      ...(t.live && t.processNote !== undefined && t.processNote.chat === t.chat ? { processNote: { process: t.processNote.process, text: t.processNote.text } } : {}),
      ...(t.live && processStops.size > 0 ? { stopping: stoppingIn(t.tab, t.chat) } : {}),
      limits: t.live && confirmed() !== null && t.limits !== undefined && t.limits.chat === t.chat ? { access: t.limits.access, plan: t.limits.plan, off: t.limits.off } : null,
    })),
    tasks: panelTasks(state.tasks),
    lastError,
    approvalMode,
    appSettings,
    prompts: (prompts ?? []).map((p) => ({ name: p.name, line: promptLine(p.text) })),
    modePending: modeAsked !== null,
    modeNote,
    ...(appCopy.note === null ? {} : { update: appCopy.note }),
    dropped,
    pathStyle: state.pathStyle,
    waiting: link.pending.length,
    notices: state.notices,
    session: confirmed(),
  };
}

function safePost(port: chrome.runtime.Port, msg: BgToContent | BgToPanel): boolean {
  try {
    port.postMessage(msg);
    return true;
  } catch {
    return false;
  }
}

// ---- link ----------------------------------------------------------------------

function createSocket(url: string): SocketLike {
  const ws = new WebSocket(url);
  const s: SocketLike = {
    get readyState() {
      return ws.readyState;
    },
    send: (d) => ws.send(d),
    close: (code, reason) => ws.close(code, reason),
    onopen: null,
    onclose: null,
    onerror: null,
    onmessage: null,
  };
  ws.onopen = (ev) => s.onopen?.(ev);
  ws.onclose = (ev) => s.onclose?.({ code: ev.code, reason: ev.reason });
  ws.onerror = (ev) => s.onerror?.(ev);
  // Binary frames are delivered as Blob/ArrayBuffer and rejected by the validator.
  ws.onmessage = (ev: MessageEvent<unknown>) => s.onmessage?.({ data: ev.data });
  return s;
}

/**
 * The stored pairing is the link key `K` (and, for a moment after a pairing
 * whose last step was cut off, a newer key waiting to be checked): it is all
 * the session exchange needs. Only a pairing that ends with `welcome`, the
 * engine's own proof and the user's own unpair change it.
 */
const pairingStore: PairingStore = storagePairing(chrome.storage.local);

/** The app's copy of the extension, and loading it again when it is newer. */
const appCopy = new AppCopy({
  version: chrome.runtime.getManifest().version,
  versionName: chrome.runtime.getManifest().version_name,
  firefox: browserApi.kind() === 'firefox',
  installType: async () => (await chrome.management.getSelf()).installType,
  storage: {
    get: (key) => chrome.storage.local.get(key),
    set: (values) => chrome.storage.local.set(values),
  },
  busy: () =>
    confirmed() === null ||
    waitingAnswers(state, confirmed()) > 0 ||
    Object.values(state.tasks).some(taskActive) ||
    Object.values(state.sendLog).some((r) => r.status === 'pending') ||
    says.size > 0 ||
    // Something was asked of the app, and its answer is still to come.
    link.pending.length > 0 ||
    Object.values(state.tasks).some((t) => t.undo?.pending === true) ||
    processStops.size > 0 ||
    modeAsked !== null,
  reload: () => chrome.runtime.reload(),
  changed: () => changed(),
  log: (line) => log(line),
});

const link = new LinkClient(
  {
    createSocket,
    extVersion: chrome.runtime.getManifest().version,
    origin: browserApi.ownOrigin(),
    pairing: pairingStore,
    sites: () => siteList(PROVIDERS),
    log,
  },
  {
    status: (s) => {
      linkStatus = s;
      if (s.kind === 'app_not_found' || s.kind === 'disconnected') lastFailure = s;
      else if (s.kind !== 'connecting') lastFailure = null;
      if (s.kind === 'connected') awaySince = null;
      else if (awaySince === null) {
        awaySince = Date.now();
        setTimeout(updateChips, AWAY_CHIP_MS + 50);
      }
      // Without a session nothing the panel shows for an open task can be acted on.
      if (s.kind !== 'connected') endSession();
      changed();
    },
    welcome: (w) => {
      state.pathStyle = w.pathStyle;
      startSession();
      appCopy.welcome(w.extensionVersion);
      // A new session: the engine knows nothing about our tabs yet.
      announcer.clear();
      for (const t of Object.values(state.tabs)) if (t.live) announcer.announce(t);
      changed();
    },
    message: (m) => void ready.then(() => onEngine(m)),
    invalid: (why) => {
      dropped++;
      log(`ignored invalid message from the app: ${why}`);
      changed();
    },
    outbox: (items) => {
      state.outbox = items.slice();
      changed();
    },
    lost: ({ type, why }) => {
      const words = lostWords(type);
      notify(null, 'lost', en(why === 'outbox_full' ? words.full : words.large));
    },
  },
);

/**
 * The current link session: a new token for each `welcome`, null while no
 * session is open (and after a worker restart, until the next `welcome`).
 * Everything the app says is stamped with it: tasks and requests remember
 * the session the app last spoke of them in.
 *
 * Right after `welcome` the app names every task it knows and ends with
 * `synced` (docs/protocol.md section 3, "After welcome"). Until then nothing
 * shown for an open task is trusted, and nothing can be answered: the
 * confirmed session is null. On `synced` the list is complete, and a task the
 * app did not name is gone. The link closes a session whose `synced` does not
 * come within its deadline (SYNC_TIMEOUT_MS) and connects again.
 */
let session: string | null = null;
let synced = false;

/** The session whose task list is complete, or null: what may be answered and trusted. */
function confirmed(): string | null {
  return synced ? session : null;
}

function startSession(): void {
  session = crypto.randomUUID();
  synced = false;
  approvalMode = null;
  appSettings = null;
  modeAsked = null;
  modeNote = null;
  // The app's answers belong to the session they came in; the app restates what is still so.
  lastError = null;
  for (const t of Object.values(state.tasks)) clearTaskError(t);
  // Another app may be newer: what an old one could not do is asked again.
  processStops.clear();
  for (const t of Object.values(state.tabs)) delete t.processNote;
}

function endSession(): void {
  session = null;
  synced = false;
  approvalMode = null;
  appSettings = null;
  // Parts asked for in the session that ended will not come: those sends type nothing.
  for (const [id, w] of partWaiters) {
    partWaiters.delete(id);
    w.fail(new AttachError(ATTACH_WORDS.fetch));
  }
  modeAsked = null;
}

/** `synced`: every task the app knows was named. The rest are gone, and held messages for them are dropped. */
function onSynced(named: number): void {
  if (session === null) return;
  synced = true;
  if (settleUnconfirmed(state, session)) log('tasks the app did not name after it reconnected are shown as gone');
  log(`the app named ${count(named)} task${named === 1 ? '' : 's'} after it reconnected`);
  link.releaseHeld((msg) => {
    const t = state.tasks[msg.task];
    // Nothing more goes out for a task the app no longer has; an ended task can still be undone.
    return t !== undefined && t.gone !== true;
  });
  // Only now is it known what is still going on.
  void appCopy.look();
}

function announce(t: TabRecord): void {
  announcer.announce(t);
}

function toTab(tab: number, msg: BgToContent): boolean {
  const p = contentPorts.get(tab);
  return p !== undefined && safePost(p, msg);
}

/** Probes asked of chat pages and not answered yet (see probes.ts). */
const probes = new ProbeRouter((tab, rid, trace) => toTab(tab, trace ? { k: 'probe', rid, trace: true } : { k: 'probe', rid }));

/** "Attach a page" (src/background/page-attach.ts): the file from the side panel to the chat page. */
const pageAttaches = new PageAttaches({
  tab: (tab) => {
    const t = state.tabs[String(tab)];
    return t === undefined ? undefined : { live: t.live, provider: PROVIDERS.find((p) => p.id === t.provider) };
  },
  taskRuns: (tab) => Object.values(state.tasks).some((x) => x.tab === tab && x.gone !== true && (x.state === 'running' || x.state === 'waiting_approval')),
  messageWaits,
  send: toTab,
  newId: () => crypto.randomUUID(),
});

/** Chat tabs whose message box may still hold a page file the user attached (the page keeps it; told here for the panel). */
const pageFiles = new Set<number>();

/** Gives back what "Attach a page" asked for when no side panel is left to (src/background/access-keeper.ts). */
const accessKeeper = new AccessKeeper(browserAccess);

/** `say` messages handed to a page and not answered yet, by request id. */
const says = new Map<string, { engineId: string; gen: number; tab: number }>();

/** Whether a text of Galamay's is held, being typed or waiting to be typed again on the page of `tab`. */
function messageWaits(tab: number): boolean {
  return (heldIn.get(tab)?.size ?? 0) > 0 || (typingIn.get(tab)?.size ?? 0) > 0 || resendIn.has(tab);
}

/** Whether a `say` for `tab` could not be typed at once: the site's gap, a text on its way or a file of the user in the box. */
function sayWaits(tab: number, site: string): boolean {
  return !pacer.idle(site) || messageWaits(tab) || pageFiles.has(tab) || [...says.values()].some((s) => s.tab === tab);
}

/**
 * The app asks for a message to be typed and sent as the user's own (protocol
 * section 3, `say`). Routed to the page of `tab` like a `send_text`, at the
 * pace the user set for the site, but with no send record, no task and no
 * status of Galamay typing: the page reports the message as the user's.
 * Answered with `delivery`. With `now` it is typed at once or answered
 * `chat_busy`: the app checked what holds now, not what may hold later.
 */
function onSay(engineId: string, tab: number, text: string, chat?: string, now = false): void {
  const gen = link.sessionGeneration;
  const t = state.tabs[String(tab)];
  if (t === undefined) return reply(engineId, false, 'unknown_tab');
  if (!contentPorts.has(tab)) return reply(engineId, false, 'tab_not_available');
  if (now && sayWaits(tab, t.provider)) return reply(engineId, false, 'chat_busy');
  pacer.run(t.provider, () => {
    // No session, or a new one meanwhile: the app that asked is gone, and nothing is typed for it any more.
    if (!link.isReady || link.sessionGeneration !== gen) return false;
    // The tab went on to another conversation: the message is not for that one.
    const page = state.tabs[String(tab)];
    if (chat !== undefined && page?.chat !== chat) {
      reply(engineId, false, 'chat_changed');
      return false;
    }
    const rid = crypto.randomUUID();
    says.set(rid, { engineId, gen, tab });
    // The page looks again itself: it may have moved on before this worker heard of it.
    const conv = chat !== undefined && page !== undefined ? { chatId: page.chatId, session: page.session } : undefined;
    if (toTab(tab, { k: 'say', rid, text, ...(conv !== undefined ? { conv } : {}), ...(now ? { now: true } : {}) })) return true;
    says.delete(rid);
    reply(engineId, false, 'tab_not_available');
    return false;
  });
}

/** `set_page_mode` requests handed to a page and not answered yet, by request id. */
const modeAsks = new Map<string, { engineId: string; gen: number; tab: number; mode: SiteMode }>();

/** Answers a `set_page_mode` of the app (section 3, `page_mode_result`). */
function replyMode(engineId: string, ok: boolean, mode: SiteMode | null, error?: string): void {
  link.send({ type: 'page_mode_result', re: engineId, ok, ...(mode !== null ? { mode } : {}), ...(error !== undefined ? { error } : {}) });
}

/**
 * The app asks for the site's own mode switch to be pressed (section 3,
 * `set_page_mode`): routed to the page of `tab`, which presses only that
 * switch, reads the mode again and answers. It is a change of the site's page,
 * never of a Galamay permission or setting.
 */
function onSetPageMode(engineId: string, tab: number, mode: SiteMode, anyChat: boolean): void {
  const gen = link.sessionGeneration;
  if (state.tabs[String(tab)] === undefined) return replyMode(engineId, false, null, 'The extension does not know this tab.');
  const rid = crypto.randomUUID();
  modeAsks.set(rid, { engineId, gen, tab, mode });
  if (!toTab(tab, { k: 'set_mode', rid, mode, anyChat })) {
    modeAsks.delete(rid);
    replyMode(engineId, false, null, 'The page of this tab is not available.');
  }
}

/** The app asked whether the page of `tab` still looks as expected: answered with counts and a verdict, never page text. */
function onProbe(engineId: string, tab: number, trace: boolean): void {
  const gen = link.sessionGeneration;
  // The site the tab was last known on, or "unknown" for a tab the extension never saw.
  const provider = state.tabs[String(tab)]?.provider ?? UNKNOWN_PROVIDER;
  probes.ask(
    tab,
    (a) => {
      // A new session meanwhile: the app that asked is gone.
      if (link.sessionGeneration !== gen) return;
      // The trace only when asked: the page's entries and this tab's own, in time order. A page that did not answer adds none.
      const extra = trace ? { trace: mergeTrace(a.trace ?? [], bgTrace.list(tab)) } : {};
      link.send({ type: 'probe_result', re: engineId, tab, provider, ok: a.ok, checks: a.checks, busy: a.busy, composer_chars: a.composerChars, ...extra });
    },
    trace,
  );
}

/**
 * The user stopped `task`: the page that shows its conversation stops the AI, and no reply there is passed on
 * until the next message. The app holds the stop too, once it hears of it; it may be away now, or have lost the
 * task when it is back. False when the page was not reached or shows another conversation by now.
 */
function stopPage(task: string, tab: number): boolean {
  const t = state.tabs[String(tab)];
  if (t === undefined || (state.tasks[task]?.chat ?? t.chat) !== t.chat) return false;
  t.stopped = t.chat;
  // A reply that ended before the Stop and waits for the app does not go out after it.
  link.takeBack((msg) => msg.type === 'assistant_done' && msg.tab === t.tab && msg.chat === t.chat);
  return toTab(t.tab, { k: 'stop_reply' });
}

/** Said under a program the app did not stop: an older app has no way to from here. */
const PROCESS_STOP_OLD = trMark('Update the Galamay app to stop it from here.');
const PROCESS_STOP_FAILED = trMark('It was not stopped. Stop it in the Galamay app.');

/** Tasks stopped in the side panel whose page was told already: the app's word on them stops nothing a second time. */
const stoppedHere = new Set<string>();

function onEngine(m: SessionMessage): void {
  if (trace?.on) trace.engineMessages++;
  // Between `welcome` and `synced` the app restates what it knows. That is no news of a task:
  // a task keeps its place among its tab's tasks, so an older one restated never hides a newer one.
  const syncing = session !== null && !synced;
  const now = syncing && 'task' in m ? (state.tasks[m.task]?.updatedAt ?? Date.now()) : Date.now();
  // An ended task the extension does not hold is not shown (section 3, "After welcome").
  if (syncing && m.type === 'task_state' && !state.tasks[m.task] && !OPEN_STATES.includes(m.state)) return;
  switch (m.type) {
    case 'instructions': {
      const t = state.tabs[String(m.tab)];
      if (!t) {
        dropped++;
        log(`instructions for unknown tab ${m.tab}`);
        changed();
        return;
      }
      if (!m.text.trimStart().startsWith('[galamay instructions]')) {
        dropped++;
        log('instructions without the [galamay instructions] marker were refused');
        changed();
        return;
      }
      // The user's folder notes ride behind the block; the page puts them in once, with a chat's first block.
      const block = m.notes === undefined ? m.text : joinNotes(m.text, m.notes);
      t.instructions = block;
      if (m.limits === undefined) delete t.limits;
      else t.limits = { chat: t.chat, ...m.limits };
      toTab(m.tab, { k: 'instructions', text: block });
      save();
      changed();
      return;
    }
    case 'send_text':
      onSendText(m.id, m.tab, m.task, m.seq, m.text, m.attachments ?? [], m.chat);
      return;
    case 'probe':
      onProbe(m.id, m.tab, m.trace === true);
      return;
    case 'say':
      onSay(m.id, m.tab, m.text, m.chat, m.now === true);
      return;
    case 'set_page_mode':
      onSetPageMode(m.id, m.tab, m.mode, m.any_chat === true);
      return;
    case 'attachment_part': {
      const w = partWaiters.get(m.re);
      if (!w) return;
      partWaiters.delete(m.re);
      if (m.task !== w.task || m.attachment !== w.attachment || m.offset !== w.offset) w.fail(new AttachError(ATTACH_WORDS.mismatch));
      else w.done({ data: m.data, last: m.last });
      return;
    }
    case 'settings':
      appSettings = { longResultsAsFile: m.long_results_as_file, aiAttachments: m.ai_attachments };
      prompts = m.prompts ?? [];
      for (const tab of contentPorts.keys()) toTab(tab, { k: 'prompts', list: prompts });
      // An app from before there were languages names none and is in English.
      chrome.storage.local.set({ [LANGUAGE_KEY]: m.language ?? 'en' }).then(readLanguage, (e: unknown) => log(`could not keep the language: ${String(e)}`));
      break;
    case 'cards':
      applyCards(state, m, now, session);
      break;
    case 'approval':
      applyApproval(state, m, now, session);
      break;
    case 'task_state':
      applyTaskState(state, m, now, session);
      if (trace?.on) trace.states[m.task] = { state: m.state, at: Date.now() };
      // Stopped in the app: the page stops the AI too, as it does at once for a Stop in the side panel.
      if (m.by_user === true && !stoppedHere.delete(m.task)) stopPage(m.task, m.tab);
      break;
    case 'synced':
      onSynced(m.tasks);
      break;
    case 'mode':
      approvalMode = m.mode;
      if (m.re !== undefined && m.re === modeAsked) {
        modeAsked = null;
        modeNote = null;
      }
      break;
    case 'processes': {
      // Display only: the newest list for a chat replaces what the tab showed for it.
      const t = state.tabs[String(m.tab)];
      if (t) {
        t.processes = { chat: m.chat, list: m.list, at: Date.now() };
        // What was not stopped has ended since: nothing is left to say about it.
        if (t.processNote !== undefined && !m.list.some((p) => p.id === t.processNote?.process && p.running)) delete t.processNote;
        // A program that no longer runs was answered: a Stop for it is not out any more.
        for (const [id, s] of processStops) if (s.tab === m.tab && s.chat === m.chat && !m.list.some((p) => p.id === s.process && p.running)) processStops.delete(id);
      }
      break;
    }
    case 'undo_report':
      applyUndoReport(state, m, now);
      requests.delete(m.re);
      break;
    case 'error': {
      const part = m.re !== undefined ? partWaiters.get(m.re) : undefined;
      if (part && m.re !== undefined) {
        // The app no longer holds the file (or never did): nothing of this send is typed.
        partWaiters.delete(m.re);
        log(`app error ${m.code}: ${m.message}`);
        part.fail(new AttachError(ATTACH_WORDS.fetch));
        break;
      }
      if (m.re !== undefined && m.re === modeAsked) {
        // The app changed nothing; its next `mode` (or the one in force) stands.
        log(`app error ${m.code}: ${m.message}`);
        modeAsked = null;
        modeNote = modeErrorWords(m.code, approvalMode);
        break;
      }
      const stop = m.re !== undefined ? processStops.get(m.re) : undefined;
      if (stop !== undefined && m.re !== undefined) {
        processStops.delete(m.re);
        log(`app error ${m.code}: ${m.message}`);
        const t = state.tabs[String(stop.tab)];
        // Only of a program the app still names as running: one that has ended by now was not left running.
        if (t?.processes?.chat === stop.chat && t.processes.list.some((p) => p.id === stop.process && p.running)) t.processNote = { chat: stop.chat, process: stop.process, text: m.code === 'unknown_type' ? PROCESS_STOP_OLD : PROCESS_STOP_FAILED };
        break;
      }
      const req = m.re !== undefined ? requests.get(m.re) : undefined;
      if (m.re !== undefined) requests.delete(m.re);
      // An error to a message of one tab goes into that tab's trace: its code only, never the app's words.
      const errTab = m.re === undefined ? undefined : (sentFor.get(m.re) ?? replies.get(m.re) ?? (req ? state.tasks[req.task]?.tab : undefined));
      if (errTab !== undefined) bgTrace.add(errTab, `bg error code=${m.code}`);
      // The code and the app's message go to the log; the user gets plain words.
      log(`app error ${m.code}: ${m.message}`);
      if (m.code === 'turn_used') {
        // A reply written again for a turn already handled: nothing of it ran. Not a failure.
        const tab = m.re !== undefined ? (replies.get(m.re) ?? null) : null;
        if (m.re !== undefined) replies.delete(m.re);
        addNotice(state, tab, 'replaced', TURN_USED_WORDS, Date.now());
        break;
      }
      const t = req ? state.tasks[req.task] : undefined;
      if (!t || !req) {
        lastError = appErrorWords(m.code, m.message);
        break;
      }
      if (req.decision) {
        // The app decided nothing of this answer: its calls can be answered again if still offered.
        if (m.code === 'preview_mismatch') previewChanged(t, req.decision);
        else takeBackSent(t, req.decision.calls);
      }
      if (m.code !== 'preview_mismatch' || !req.decision) {
        t.error = taskErrorWords(req.what, m.code);
        t.errorCode = m.code;
      }
      // Only this part of a two-part answer was refused: say so, so nobody takes the other part for refused too.
      if (req.decision?.part === true && t.error !== null) t.error = partRefusedWords(t.error);
      if (req.what === 'undo' && t.undo?.pending) t.undo = null;
      break;
    }
  }
  changed();
}

/**
 * The app decided nothing because the request changed after the user saw
 * it. The recorded answer is taken back, the newest request for the task is
 * shown (the one the panel has, which may be newer than the one answered),
 * and the user is told why it asks again.
 */
function previewChanged(t: TaskView, sent: { calls: DecidedCall[]; approval: ApprovalView }): void {
  if (!t.approval && t.state === 'waiting_approval') t.approval = sent.approval;
  const a = t.approval;
  if (a) takeBackSent(t, sent.calls);
  t.error = PREVIEW_CHANGED_WORDS;
  t.errorCode = 'preview_mismatch';
}

function reply(engineId: string, ok: boolean, error?: string): void {
  link.send(error === undefined ? { type: 'delivery', re: engineId, ok } : { type: 'delivery', re: engineId, ok, error });
}

/**
 * The result of one `(task, seq)` is known. Answers every engine request
 * waiting for it on the current connection, and keeps the result for
 * repeats unless the text was certainly not sent.
 */
function settleSend(key: string, ok: boolean, error?: string): void {
  const r = state.sendLog[key];
  if (r?.status !== 'pending') return; // the first result stands
  if (!ok && notTyped(error)) delete state.sendLog[key];
  else {
    r.status = 'done';
    r.ok = ok;
    if (error !== undefined) r.error = error;
    r.at = Date.now();
    pruneSendLog(state);
  }
  const gen = link.sessionGeneration;
  const waiters = (waiting.get(key) ?? []).filter((w) => w.gen === gen);
  waiting.delete(key);
  // The result is stored before the app hears it. A worker that stops after answering
  // would otherwise find the send still pending, take it for one the page lost, and
  // answer a repeat with a failure for a text that was typed. If the write fails, the
  // record kept in memory still answers repeats; after a restart a pending record is
  // settled as possibly sent, never typed again.
  void storeDurable().then(() => {
    // A new session meanwhile: the app asks again, and the stored result answers it.
    if (link.sessionGeneration !== gen) return;
    for (const w of waiters) reply(w.engineId, ok, error);
  });
}

/** Holds Galamay's messages so each site gets the shortest time between them the user set. */
const pacer = new Pacer((site) => pacingFor(site, state.settings.pacing[site]), Date.now, PACING_SPREAD);

function onSendText(engineId: string, tab: number, task: string, seq: number, text: string, attachments: readonly Attachment[], named?: string): void {
  const gen = link.sessionGeneration;
  if (!text.startsWith(GALAMAY_MARKER)) {
    reply(engineId, false, 'missing_marker');
    return;
  }
  const key = sendKey(task, seq);
  const known = state.sendLog[key];
  // Switched off in the browser, or not used in this chat: nothing is typed and nothing is
  // recorded, so the text can be typed once Galamay is used there again. The app sends it once
  // more and then pauses the task with these words (protocol section 9, "Delivery"); a send
  // already being typed finishes.
  if (!activeIn(tab) && known === undefined) {
    const page = state.tabs[String(tab)];
    reply(engineId, false, page !== undefined && modeOn(state.settings, page.provider) === 'ask' ? NOT_IN_USE : SWITCHED_OFF);
    return;
  }
  if (known?.status === 'done') {
    // Typed before: answer with the earlier result, type nothing. A result settled a
    // moment ago may still be on its way to storage; the answer waits for it, as the first did.
    const { ok, error } = known;
    void lastDurable.then(() => {
      if (link.sessionGeneration === gen) reply(engineId, ok, error);
    });
    return;
  }
  const list = waiting.get(key) ?? [];
  list.push({ engineId, gen });
  waiting.set(key, list);
  if (known) {
    // Being typed now: this request gets the same answer. Unless the page waits for its tab to be shown.
    if (parkedIn.get(tab)?.has(key) === true) answerBusy(key);
    return;
  }
  if (!contentPorts.has(tab)) {
    waiting.delete(key);
    reply(engineId, false, 'tab_not_available');
    return;
  }
  state.sendLog[key] = { tab, status: 'pending', ok: false, at: Date.now() };
  // The app's own word for whose results these are; the tab may have gone on while they were on their way here.
  const chat = named ?? state.tabs[String(tab)]?.chat;
  pruneSendLog(state);
  // The record must be stored before typing starts, so neither a worker restart nor a
  // browser restart can lose it. If it cannot be stored, nothing is typed.
  void storeDurable().then((stored) => {
    if (state.sendLog[key]?.status !== 'pending') return; // settled meanwhile (the page left)
    if (!stored) {
      notRecorded(key, tab);
      return;
    }
    // Every file is fetched and checked before anything goes to the page; one that fails stops the send.
    void fetchAll(attachments, askPart(task)).then(
      (files) => {
        // Galamay's messages on one site keep the gap the user set (Settings); the user's own are never held.
        pacer.run(state.tabs[String(tab)]?.provider ?? '', () => {
          if (state.sendLog[key]?.status !== 'pending') return false; // settled while it waited (the page left)
          const page = state.tabs[String(tab)];
          // The user opened another chat while it waited: results of one chat never go into another.
          if (page === undefined || page.chat !== chat) {
            settleSend(key, false, 'chat_changed');
            return false;
          }
          // The user stopped the work while it waited: nothing more is typed for it.
          if (page.stopped === page.chat) {
            settleSend(key, false, 'chat_busy');
            return false;
          }
          const handed =
            files.every((f, index) => toTab(tab, { k: 'file', key, index, name: f.name, mime: f.mime, b64: f.b64 })) &&
            toTab(tab, { k: 'send_text', rid: crypto.randomUUID(), key, text, task, session: page.session, ...(files.length > 0 ? { files: files.length } : {}) });
          if (handed) {
            markSend(typingIn, tab, key, true);
            changed();
            return true;
          }
          settleSend(key, false, 'tab_not_available');
          return false;
        });
      },
      (e: unknown) => {
        settleSend(key, false, e instanceof AttachError ? e.message : ATTACH_WORDS.fetch);
      },
    );
  });
}

/**
 * The message `key` was pressed in a background tab, and whether the site took
 * it shows once the tab is looked at. That can take hours, so the app hears
 * `chat_busy`: it counts that as no failure and asks again every two seconds,
 * and the first ask after the send is settled gets its result.
 */
function answerBusy(key: string): void {
  const gen = link.sessionGeneration;
  const waiters = (waiting.get(key) ?? []).filter((w) => w.gen === gen);
  waiting.delete(key);
  for (const w of waiters) reply(w.engineId, false, 'chat_busy');
}

/** The send record could not be stored: nothing was typed, and the app is told so. */
function notRecorded(key: string, tab: number): void {
  delete state.sendLog[key];
  const gen = link.sessionGeneration;
  const waiters = (waiting.get(key) ?? []).filter((w) => w.gen === gen);
  waiting.delete(key);
  for (const w of waiters) reply(w.engineId, false, 'not_recorded');
  notify(
    tab,
    'lost',
    en(trMark('Galamay could not save its record of a message for the AI, so it did not type it. The app was told. If this keeps happening, restart the browser.')),
  );
}

/** Sends of a tab still marked pending: the page that was typing them is gone. */
function pageLeft(tab: number, except: ReadonlySet<string> = new Set()): void {
  for (const [key, r] of Object.entries(state.sendLog)) {
    if (r.tab === tab && r.status === 'pending' && !except.has(key)) settleSend(key, false, 'page_left_during_send');
  }
}

// ---- content scripts ---------------------------------------------------------

function senderProvider(s: chrome.runtime.MessageSender | undefined): ProviderSpec | null {
  if (!s || s.id !== chrome.runtime.id || s.frameId !== 0 || typeof s.tab?.id !== 'number') return null;
  let origin = s.origin;
  if (!origin && s.url) {
    try {
      origin = new URL(s.url).origin;
    } catch {
      return null;
    }
  }
  return origin ? providerForOrigin(PROVIDERS, origin) : null;
}

/** What was known of the page a tab showed, and what still waits for an answer from it, when that page is gone. */
function forgetPage(tab: number): void {
  // The next page has been told nothing yet: without this it would never get its chip.
  chips.delete(tab);
  activities.delete(tab);
  typingIn.delete(tab);
  heldIn.delete(tab);
  parkedIn.delete(tab);
  resendIn.delete(tab);
  notSentUntil.delete(tab);
  pageAttaches.left(tab);
  pageFiles.delete(tab);
  for (const [rid, w] of says) {
    if (w.tab !== tab) continue;
    says.delete(rid);
    if (w.gen === link.sessionGeneration) reply(w.engineId, false, 'page_left_during_send');
  }
  for (const [rid, w] of modeAsks) {
    if (w.tab !== tab) continue;
    modeAsks.delete(rid);
    if (w.gen === link.sessionGeneration) replyMode(w.engineId, false, null, 'The page was left before it answered.');
  }
}

function onContentConnect(port: chrome.runtime.Port, provider: ProviderSpec, tab: number): void {
  const prev = contentPorts.get(tab);
  if (prev && prev !== port) {
    // The tab went straight to another chat page, which connected before the old one's end was told
    // (and closing a port here never fires onDisconnect here). Its sends are settled by the `hello`.
    prev.disconnect();
    forgetPage(tab);
  }
  contentPorts.set(tab, port);
  const timer = closeTimers.get(tab);
  if (timer !== undefined) {
    clearTimeout(timer);
    closeTimers.delete(tab);
  }
  port.onMessage.addListener((raw: unknown) => {
    const m = parseContentMessage(raw);
    if (m === null) {
      notify(tab, 'unreadable', en(trMark('A message from the chat page could not be read and was not passed on. If a reply seems to be missing, check the chat.')));
      return;
    }
    onContent(tab, provider, port, m);
  });
  port.onDisconnect.addListener(() => {
    if (contentPorts.get(tab) !== port) return;
    contentPorts.delete(tab);
    // The page went away while typing: we cannot know whether the text was sent.
    pageLeft(tab);
    forgetPage(tab);
    // A reload reconnects within moments; only a tab that stays away is closed.
    closeTimers.set(
      tab,
      setTimeout(() => {
        closeTimers.delete(tab);
        chatClosed(tab);
      }, CLOSE_GRACE_MS),
    );
  });
}

function chatClosed(tab: number): void {
  const t = state.tabs[String(tab)];
  if (!t) return;
  t.live = false;
  announcer.forget(tab);
  link.send({ type: 'chat_closed', tab }, true);
  changed();
}

/**
 * Takes the conversation a content message is about: derives its wire
 * `chat` and remembers it for the tab. A changed `chat` is announced with
 * the next `chat_ready`.
 */
function follow(t: TabRecord, c: Conv): string {
  const aliases = Object.keys(state.chatAliases).length;
  const chat = wireChat(state, t, t.provider, c);
  if (Object.keys(state.chatAliases).length !== aliases) durableDirty = true;
  const changedChat = chat !== t.chat;
  if (changedChat) bgTrace.add(t.tab, `bg follow chat=${shortId(t.chat)}->${shortId(chat)}`);
  t.chatId = c.chatId;
  t.session = c.session;
  t.chat = chat;
  if (changedChat) {
    // The title read was the old conversation's; the page tells the new one's once it holds.
    delete t.title;
    delete t.model;
    // The page opened another conversation: it learns the turns already used there.
    const used = state.turns[chat];
    if (used !== undefined) toTab(t.tab, { k: 'turns', turns: { [chatKey(c)]: used } });
  }
  // The engine learns of a new conversation before anything that belongs to it.
  if (changedChat && t.live) announce(t);
  return chat;
}

/** A turn was used in `chat`: kept, so a later page (even after a browser restart) never uses it again. */
function useTurn(chat: string, turn: number): void {
  if (noteTurn(state, chat, turn)) durableDirty = true;
}

function onContent(tab: number, provider: ProviderSpec, port: chrome.runtime.Port, m: ContentToBg): void {
  const key = String(tab);
  let t = state.tabs[key];
  if (m.k === 'hello') {
    if (!t || t.provider !== provider.id) {
      t = {
        tab,
        provider: provider.id,
        state: m.state,
        chatId: m.chatId,
        session: m.session,
        chat: wireChat(state, undefined, provider.id, m),
        live: true,
        instructions: null,
        delivered: {},
        expect: null,
        reported: {},
      };
      state.tabs[key] = t;
    }
    t.live = true;
    // An end of the tab's last page that still waits for the app would go out after the tab's `chat_ready`: the app would then know no such tab.
    link.takeBack((kept) => kept.type === 'chat_closed' && kept.tab === tab);
    t.state = m.state;
    t.problems = m.problems;
    t.notes = m.notes;
    // A page just loaded has not been looked at yet; it probes itself a moment after it starts.
    t.probeFailed = false;
    // A page that says hello uses Galamay in no chat until it says otherwise.
    t.inUse = false;
    follow(t, m);
    // After a worker restart: sends this page is neither typing nor reporting were lost with an earlier page.
    pageLeft(tab, new Set(m.inflight));
    if (m.lost > 0) {
      addNotice(
        state,
        tab,
        'lost',
        m.lost === 1
          ? en(trMark('1 message from the chat page could not be kept while Galamay was restarting and was not passed on. If a reply seems to be missing, check the chat.'))
          : en(trMark('{count} messages from the chat page could not be kept while Galamay was restarting and were not passed on. If a reply seems to be missing, check the chat.'), { count: count(m.lost) }),
        Date.now(),
      );
    }
    const used = state.turns[t.chat];
    if (chipLanguage !== null && chipLanguage.code !== 'en') safePost(port, { k: 'language', ...chipLanguage });
    safePost(port, {
      k: 'init',
      instructions: t.instructions,
      delivered: t.delivered,
      expect: t.expect,
      reported: t.reported,
      turns: used === undefined ? {} : { [chatKey(m)]: used },
      mode: modeOn(state.settings, t.provider),
      chosen: state.chosen[t.provider] ?? [],
      collapse: state.settings.collapse,
      skipCard: state.settings.skipCard,
    });
    if (prompts !== null) safePost(port, { k: 'prompts', list: prompts });
    browserApi.enablePanelFor(tab, `${PATHS.sidePanel}?tab=${tab}`);
    announce(t);
    changed();
    return;
  }
  if (!t) {
    // Must say hello first; a page that did not is not followed.
    if (m.k === 'assistant_done') bgTrace.add(tab, `bg assistant_done turn=${m.turn} sent=false why=unknown_tab`);
    notify(tab, 'unreadable', en(trMark('A message from the chat page came before the page was known and was not passed on. Reload the chat page.')));
    return;
  }
  switch (m.k) {
    case 'state':
      t.state = m.state;
      t.problems = m.problems;
      t.notes = m.notes;
      follow(t, m);
      announce(t);
      break;
    case 'user_message': {
      // A message the app sent by itself is passed on, and is not the user's act. The page
      // knows which one it typed: the words alone do not say, since the user may copy them.
      const own = m.own === true;
      if (!own) notSentUntil.delete(tab);
      const userChat = follow(t, m);
      // A new message: how the last task ended is no news on the page any more.
      const ended = Object.values(state.tasks).filter((x) => x.tab === tab).sort(newerFirst)[0];
      if (ended !== undefined && !taskActive(ended)) t.endSeen = ended.task;
      delete t.stopped;
      bgTrace.add(tab, `bg user_message turn=${m.turn} chat=${shortId(userChat)}`);
      useTurn(userChat, m.turn);
      t.expect = { key: chatKey(m), turn: m.turn };
      // The user's own message in the chat closes every request waiting in that tab, all parts (section 3).
      if (!own) for (const task of Object.values(state.tasks)) if (task.tab === tab) task.approval = null;
      if (m.text.length > REPLY_MAX_CHARS) {
        // A frame holds at most 1 MiB; the app uses the start of a message as the task's goal.
        sentForTab(link.send({ type: 'user_message', tab, text: cutUnits(m.text, REPLY_MAX_CHARS), ...(own ? { own } : {}) }, true), tab);
        addNotice(
          state,
          tab,
          'cut',
          en(trMark('Your message has {chars} characters. Only the first {max} were passed to the app.'), { chars: count(m.text.length), max: count(REPLY_MAX_CHARS) }),
          Date.now(),
        );
      } else sentForTab(link.send({ type: 'user_message', tab, text: m.text, ...(own ? { own } : {}) }, true), tab);
      break;
    }
    case 'expect':
      useTurn(follow(t, m), m.turn);
      t.expect = { key: chatKey(m), turn: m.turn };
      bgTrace.add(tab, `bg expect turn=${m.turn}`);
      break;
    case 'assistant_done': {
      const k = chatKey(m);
      const chat = follow(t, m);
      // A reply written again (regenerated, or its message edited) keeps the turn it replaces;
      // the app decides what to do with it. Anything else is reported once per turn.
      if (m.again !== true && (t.reported[k] ?? 0) >= m.turn) {
        log(`turn ${m.turn} in tab ${tab} was already reported`);
        bgTrace.add(tab, `bg assistant_done turn=${m.turn} sent=false why=already_reported`);
        return;
      }
      if ((t.reported[k] ?? 0) < m.turn) t.reported[k] = m.turn;
      useTurn(chat, m.turn);
      if (t.expect && t.expect.turn <= m.turn) t.expect = null;
      if (t.stopped === chat) {
        bgTrace.add(tab, `bg assistant_done turn=${m.turn} sent=false why=stopped`);
        break;
      }
      if (m.text === null || m.text.length > REPLY_MAX_CHARS) {
        // Protocol section 3, "Reply size": sent without its text, never cut.
        const chars = m.text === null ? m.chars : m.text.length;
        const over = sentForTab(link.send({ type: 'assistant_done', tab, chat, turn: m.turn, complete: m.complete, oversize: { chars, limit: REPLY_MAX_CHARS } }, true), tab);
        bgTrace.add(tab, `bg assistant_done turn=${m.turn} sent=${over !== null} why=${over !== null ? 'oversize' : 'link_down'}`);
        addNotice(
          state,
          tab,
          'oversize',
          en(trMark("The AI's reply was too large for Galamay: it has {chars} characters and the limit is {max}. Galamay did not read it, so nothing in it was run. The app asks the AI for a shorter reply."), {
            chars: count(chars),
            max: count(REPLY_MAX_CHARS),
          }),
          Date.now(),
        );
      } else {
        const id = sentForTab(link.send({ type: 'assistant_done', tab, chat, turn: m.turn, text: m.text, complete: m.complete }, true), tab);
        // Not sent now means the link is down: the message waits in the outbox for it.
        bgTrace.add(tab, `bg assistant_done turn=${m.turn} sent=${id !== null} why=${id !== null ? 'ok' : 'link_down'}`);
        if (id !== null) {
          replies.set(id, tab);
          keepNewest(replies, 200);
        }
      }
      break;
    }
    case 'reply_unread': {
      const k = chatKey(m);
      const chat = follow(t, m);
      if ((t.reported[k] ?? 0) < m.turn) t.reported[k] = m.turn;
      useTurn(chat, m.turn);
      if (t.expect && t.expect.turn <= m.turn) t.expect = null;
      bgTrace.add(tab, `bg reply_unread turn=${m.turn}`);
      // Nothing goes to the app: a reply with a part missing is neither run nor answered for.
      addNotice(state, tab, 'unreadable', UNREAD_CODE_NOTICE, Date.now());
      break;
    }
    case 'delivery':
      if (state.sendLog[m.key]?.tab !== tab) {
        log(`delivery from tab ${tab} for a send it was not given`);
        return;
      }
      markSend(typingIn, tab, m.key, false);
      markSend(heldIn, tab, m.key, false);
      markSend(parkedIn, tab, m.key, false);
      settleSend(m.key, m.ok, m.error);
      break;
    case 'attach_result':
      pageAttaches.result(tab, m.rid, m.error);
      break;
    case 'page_file':
      if (m.waiting) pageFiles.add(tab);
      else pageFiles.delete(tab);
      changed();
      break;
    case 'say_result': {
      const w = says.get(m.rid);
      if (w === undefined || w.tab !== tab) break;
      says.delete(m.rid);
      if (w.gen === link.sessionGeneration) reply(w.engineId, m.ok, m.error);
      break;
    }
    case 'probe_result': {
      // The page's own look or an answer to a request: either way the panel's line follows the newest.
      t.probeFailed = !m.ok;
      if (m.rid !== null) probes.answered(tab, m.rid, { ok: m.ok, checks: m.checks, busy: m.busy, composerChars: m.composerChars, ...(m.trace !== undefined ? { trace: m.trace } : {}) });
      break;
    }
    case 'parked':
      if (state.sendLog[m.key]?.tab !== tab) return;
      markSend(parkedIn, tab, m.key, m.on);
      if (m.on) answerBusy(m.key);
      return;
    case 'held':
      if (state.sendLog[m.key]?.tab !== tab) break;
      markSend(heldIn, tab, m.key, m.on);
      break;
    case 'resend':
      if (m.at === null) resendIn.delete(tab);
      else resendIn.set(tab, { at: m.at, attempt: m.attempt, of: m.of });
      break;
    case 'instructions_delivered':
      recordDelivered(t, m.chatId, m.hash);
      break;
    case 'title':
      t.title = m.title;
      // Told only for a chat Galamay is used in, and only if it is not what the app has (see announce.ts).
      if (t.live) announce(t);
      break;
    case 'page':
      t.hidden = m.hidden;
      if (m.mode === null) delete t.mode;
      else t.mode = m.mode;
      if (m.model !== null) noteModel(state, t, m.model, Date.now());
      if (t.live) announce(t);
      break;
    case 'mode_result': {
      const w = modeAsks.get(m.rid);
      if (w === undefined || w.tab !== tab) break;
      modeAsks.delete(m.rid);
      if (m.mode === null) delete t.mode;
      else t.mode = m.mode;
      if (t.live) announce(t);
      if (w.gen !== link.sessionGeneration) break;
      // Said as ok only when the page shows the mode that was asked for.
      if ((m.result === 'ok' || m.result === 'already') && m.mode === w.mode) replyMode(w.engineId, true, m.mode);
      else if (m.result === 'ok' || m.result === 'already') replyMode(w.engineId, false, m.mode, PAGE_MODE_WORDS.not_available);
      else replyMode(w.engineId, false, m.mode, PAGE_MODE_WORDS[m.result]);
      break;
    }
    case 'stop': {
      // The chip's Stop: the task of this tab that is going on, and nothing else.
      const latest = Object.values(state.tasks).filter((x) => x.tab === tab).sort(newerFirst)[0];
      if (latest !== undefined && taskActive(latest)) stopTask(latest.task);
      break;
    }
    case 'instructions_again':
      // Kept with the tab so a reload before the next message does not bring the old record back.
      delete t.delivered[m.chatId];
      break;
    case 'insert_failed':
      notify(tab, 'not_sent', en(trMark('The prompt could not be put into the message box. Check that the chat is ready for a message, then try again.')));
      break;
    case 'in_use':
      t.inUse = m.on;
      // A title read before the chat was in use is told now.
      if (t.live) announce(t);
      if (m.remember && m.chatId !== null && setChosen(state, t.provider, m.chatId, m.on)) {
        // Every page of the site learns it: another tab showing the same chat follows.
        const ids = state.chosen[t.provider] ?? [];
        for (const other of Object.values(state.tabs)) if (other.provider === t.provider && other.tab !== tab) toTab(other.tab, { k: 'chosen', ids });
      }
      break;
    case 'send_blocked': {
      // Nothing went to the chat, so nothing goes to the app; the user is told in the panel and on the page.
      addNotice(state, tab, 'not_sent', sendBlockedWords(m.reason), Date.now());
      const until = Date.now() + NOT_SENT_CHIP_MS;
      notSentUntil.set(tab, until);
      setTimeout(() => {
        if (notSentUntil.get(tab) !== until) return;
        notSentUntil.delete(tab);
        updateChips();
      }, NOT_SENT_CHIP_MS + 50);
      break;
    }
  }
  changed();
}

// ---- panels ------------------------------------------------------------------

/** Stop, from the side panel or the chip: kept until the app has named its tasks, then sent. */
function stopTask(task: string): void {
  const t = state.tasks[task];
  const id = link.send({ type: 'stop', task }, true);
  if (id !== null) track(id, { task, what: 'stop' });
  if (t) {
    clearTaskError(t);
    // Stop closes the waiting request, all its parts: nothing of it can be answered any more.
    t.approval = null;
    if (stopPage(task, t.tab)) stoppedHere.add(task);
    t.reason = link.isSynced ? t.reason : en(trMark('Stop will be sent when the app is back.'));
    changed();
  }
}

function isOwnPage(port: chrome.runtime.Port): boolean {
  const s = port.sender;
  if (!s || s.id !== chrome.runtime.id || typeof s.url !== 'string') return false;
  return s.url.startsWith(chrome.runtime.getURL(''));
}

function onPanel(port: chrome.runtime.Port, m: PanelToBg): void {
  const refuse = (what: string, why: string, note = false): void => void safePost(port, note ? { k: 'refused', what, why, note } : { k: 'refused', what, why });
  switch (m.k) {
    case 'subscribe':
      safePost(port, { k: 'snapshot', snapshot: snapshot() });
      return;
    case 'decision': {
      if (!link.isReady) return refuse('decision', en(trMark('The Galamay app is not connected. Nothing was approved or denied.')));
      const t = state.tasks[m.task];
      const a = t?.approval;
      // Most often answered in the app a moment ago: not a failure.
      if (!t || !a) return refuse('decision', NOT_WAITING_WORDS, true);
      // Never an answer before the app has named all its tasks, nor to a request from before it
      // reconnected: the app must send it again first.
      if (!canDecide(t, confirmed())) {
        return refuse('decision', en(trMark('This request is from before the Galamay app reconnected and is being checked with it. Nothing was approved or denied.')));
      }
      for (const c of m.calls) {
        const shown = a.calls.find((x) => x.call_id === c.call_id);
        // A call the newest request leaves out is no longer offered.
        if (!shown) return refuse('decision', NOT_WAITING_WORDS, true);
        if (a.sent[c.call_id] !== undefined) return refuse('decision', en(trMark('Your answer to this was already sent. The Galamay app has not settled it yet.')), true);
        // The answer goes with the preview the user saw, never with a newer one.
        if (shown.preview !== c.preview) return refuse('decision', PREVIEW_CHANGED_WORDS);
      }
      const before = structuredClone(a);
      // Only calls that create something are remembered for the task; the others are allowed once.
      const parts = decisionParts(m.calls, a.calls, m.allow, m.remember);
      let sent = 0;
      for (const part of parts) {
        const id = link.send({ type: 'decision', task: m.task, calls: part.calls, allow: m.allow, remember: part.remember });
        if (id === null) break;
        track(id, { task: m.task, what: 'decision', decision: { calls: part.calls, approval: before, ...(parts.length > 1 ? { part: true } : {}) } });
        // Shown as sent, never as decided: the app's cards and its next request or state say what happened.
        // The request stays until the app closes it, even when every call has an answer on its way.
        markSent(state, m.task, part.calls.map((c) => c.call_id), m.allow, confirmed());
        sent++;
      }
      if (sent === 0) return refuse('decision', en(trMark('The Galamay app is not connected. Nothing was approved or denied.')));
      clearTaskError(t);
      if (sent < parts.length) {
        t.error = en(trMark('Only part of your answer was sent: the Galamay app disconnected. The changes that still show their buttons were not answered.'));
      }
      changed();
      return;
    }
    case 'stop':
      // Nothing more goes out for a task the app no longer has.
      if (state.tasks[m.task]?.gone === true) return refuse('stop', GONE_WORDS);
      stopTask(m.task);
      return;
    case 'stop_process': {
      const t = state.tabs[String(m.tab)];
      // Only a running program of the chat the tab shows, as the app last named them.
      const listed = t?.processes !== undefined && t.processes.chat === t.chat ? t.processes.list : [];
      if (t === undefined || !listed.some((p) => p.id === m.process && p.running)) return;
      // One Stop at a time for a program: a second press would be answered as not running.
      if (stoppingIn(m.tab, t.chat).includes(m.process)) return;
      delete t.processNote;
      const id = link.send({ type: 'stop_process', tab: m.tab, process: m.process });
      if (id === null) return refuse('stop_process', en(trMark('The Galamay app is not connected. The program was not stopped.')));
      processStops.set(id, { tab: m.tab, chat: t.chat, process: m.process });
      keepNewest(processStops, 100);
      changed();
      return;
    }
    case 'undo': {
      if (!link.isReady) return refuse('undo', en(trMark('The Galamay app is not connected.')));
      if (!link.isSynced) return refuse('undo', en(trMark('The Galamay app has just reconnected and is still reporting its tasks. Try again in a moment.')));
      const t = state.tasks[m.task];
      if (!t) return refuse('undo', en(trMark('Unknown task.')));
      if (t.gone === true) return refuse('undo', en(trMark('Galamay no longer has this task (it was closed or restarted). Undo it from the History in the Galamay app.')));
      const id = link.send({ type: 'undo', task: m.task });
      if (id === null) return refuse('undo', en(trMark('The Galamay app is not connected.')));
      track(id, { task: m.task, what: 'undo' });
      t.undo = { pending: true };
      clearTaskError(t);
      changed();
      return;
    }
    case 'pair': {
      const req = m.req;
      void link.pair(m.code).then((result) => safePost(port, { k: 'pair_result', req, result }));
      return;
    }
    case 'unpair':
      void link.unpair();
      return;
    case 'reconnect':
      void link.reconnectNow();
      return;
    case 'update_note_seen':
      void appCopy.dismiss();
      return;
    case 'set_mode': {
      // Only lower, only toward manual, and only once the app's word is trusted (section 7, "Approval modes").
      if (confirmed() === null || modeAsked !== null || !mayLowerMode(approvalMode, m.mode)) return;
      const id = link.send({ type: 'set_mode', mode: m.mode });
      if (id === null) return;
      modeAsked = id;
      modeNote = null;
      changed();
      return;
    }
    case 'dismiss':
      state.notices = state.notices.filter((n) => n.id !== m.id);
      changed();
      return;
    case 'mode':
      state.settings.mode = m.mode;
      applySettings();
      return;
    case 'switch':
      if (!PROVIDERS.some((p) => p.id === m.provider)) return;
      state.settings.offSites = m.on ? state.settings.offSites.filter((p) => p !== m.provider) : [...new Set([...state.settings.offSites, m.provider])];
      applySettings();
      return;
    case 'use':
      // The page decides what the conversation it shows is, and answers with `in_use`.
      toTab(m.tab, { k: 'use', on: m.on });
      return;
    case 'again':
      // The page knows which chat it shows; it forgets the block went there and tells the background to forget it too.
      toTab(m.tab, { k: 'again' });
      return;
    case 'insert': {
      const prompt = prompts?.find((p) => p.name === m.name);
      if (prompt !== undefined) toTab(m.tab, { k: 'insert', prompt });
      return;
    }
    case 'attach_page':
      pageAttaches.attach(m.tab, m.name, m.text, (error) => void safePost(port, { k: 'attach_result', req: m.req, error }));
      return;
    case 'file_gone':
      toTab(m.tab, { k: 'file_gone' });
      return;
    case 'probe':
      // Local: the page looks at itself and the panel's line follows; nothing goes to the app.
      probes.ask(m.tab, () => undefined);
      return;
    case 'send_now':
      // The page sends Galamay's text only if it is still exactly in the message box.
      if (activeIn(m.tab)) toTab(m.tab, { k: 'send_typed' });
      return;
    case 'stop_call': {
      const t = state.tasks[m.task];
      if (t === undefined || t.gone === true || !t.cards.some((c) => c.call_id === m.callId && c.status === 'running')) return;
      if (link.send({ type: 'stop_call', task: m.task, call_id: m.callId }) === null) return refuse('stop_call', en(trMark('The Galamay app is not connected. The call was not stopped.')));
      return;
    }
    case 'continue': {
      const t = state.tasks[m.task];
      // Offered only for a paused task of an app that sends its activity, which takes `resume`.
      if (t?.state !== 'paused' || t.gone === true) return;
      if (link.send({ type: 'resume', task: m.task }) === null) return refuse('continue', en(trMark('The Galamay app is not connected. The task was not continued.')));
      return;
    }
    case 'pacing':
      if (!PROVIDERS.some((p) => p.id === m.provider)) return;
      state.settings.pacing[m.provider] = pacingMs(m.ms);
      void storeDurable();
      changed();
      return;
    case 'collapse':
      state.settings.collapse = m.on;
      void storeDurable();
      for (const tab of contentPorts.keys()) toTab(tab, { k: 'collapse', on: m.on });
      changed();
      return;
    case 'skip_card':
      state.settings.skipCard = m.on;
      void storeDurable();
      for (const tab of contentPorts.keys()) toTab(tab, { k: 'skip_card', on: m.on });
      changed();
      return;
  }
}

/**
 * The mode or a site switch changed: stored with the send records, so it
 * outlives a browser restart, and told to every open chat page at once.
 */
function applySettings(): void {
  void storeDurable();
  for (const tab of contentPorts.keys()) {
    const t = state.tabs[String(tab)];
    if (t) toTab(tab, { k: 'mode', mode: modeOn(state.settings, t.provider) });
  }
  // A chat may be in use now that was not (or the other way): its title is told when it is.
  for (const t of Object.values(state.tabs)) if (t.live) announce(t);
  changed();
}

// ---- listeners (registered synchronously so a restarted worker gets its events) ----

chrome.runtime.onConnect.addListener((port) => {
  if (port.name === CONTENT_PORT) {
    const provider = senderProvider(port.sender);
    const tab = port.sender?.tab?.id;
    if (!provider || typeof tab !== 'number') {
      port.disconnect();
      return;
    }
    // Attach listeners now so no message is lost while state loads.
    const early: unknown[] = [];
    const buffer = (raw: unknown): void => void early.push(raw);
    port.onMessage.addListener(buffer);
    void ready.then(() => {
      port.onMessage.removeListener(buffer);
      onContentConnect(port, provider, tab);
      // The user opened a chat: a wait for the next try would let their first message go out without Galamay.
      lookForApp();
      for (const raw of early) {
        const m = parseContentMessage(raw);
        if (m) onContent(tab, provider, port, m);
      }
    });
    return;
  }
  if (port.name === PANEL_PORT && isOwnPage(port)) {
    panelPorts.add(port);
    port.onDisconnect.addListener(() => {
      panelPorts.delete(port);
      void accessKeeper.left(port);
    });
    port.onMessage.addListener((raw: unknown) => {
      const m = parsePanelMessage(raw);
      if (m === null) return;
      // Kept at once: a claim must be known before the grant it covers is looked at.
      if (m.k === 'page_access') accessKeeper.claim(port, m.id, m.open);
      else void ready.then(() => onPanel(port, m));
    });
    return;
  }
  port.disconnect();
});

// The chip on a chat page was clicked: the side panel of that tab opens. The message carries the click,
// which the browser asks for, so nothing is awaited before the panel is asked for.
chrome.runtime.onMessage.addListener((raw: unknown, sender) => {
  if (raw !== OPEN_PANEL || !senderProvider(sender)) return;
  browserApi.openPanel(sender.tab?.id);
});

// A new install opens the pairing page by itself: pairing is the one thing left to do.
chrome.runtime.onInstalled.addListener((details) => {
  if (details.reason === 'install') void chrome.runtime.openOptionsPage();
});

// "Attach a page": nothing it asked for stays behind (src/background/access-keeper.ts).
chrome.runtime.onStartup.addListener(() => void accessKeeper.sweep(true));
chrome.permissions.onAdded.addListener(() => accessKeeper.granted());
accessKeeper.started();

chrome.tabs.onRemoved.addListener((tab) => {
  void ready.then(() => {
    // The browser may tell of the closed tab before the page's connection ends: its sends are settled here then.
    if (contentPorts.delete(tab)) {
      pageLeft(tab);
      forgetPage(tab);
    }
    const timer = closeTimers.get(tab);
    if (timer !== undefined) clearTimeout(timer);
    closeTimers.delete(tab);
    if (state.tabs[String(tab)]?.live) chatClosed(tab);
    delete state.tabs[String(tab)];
    bgTrace.forget(tab);
    changed();
  });
});

chrome.alarms.onAlarm.addListener((alarm) => {
  // Only connects: the messages kept from before the worker stopped are put back once, below, where every worker starts.
  if (alarm.name === WAKE_ALARM) void ready.then(() => link.ensureConnected());
});

browserApi.openPanelFromToolbar();
// The shortest the browser allows (a minute before Chrome 120): an app that is started is found by then, also while the worker sleeps.
void chrome.alarms.create(WAKE_ALARM, { periodInMinutes: 0.5 });
void ready.then(() => {
  // Messages for the app kept from before the worker stopped.
  link.restoreOutbox(state.outbox);
  return link.ensureConnected();
});

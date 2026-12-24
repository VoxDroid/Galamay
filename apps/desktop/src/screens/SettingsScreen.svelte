<script lang="ts">
  // Settings: the approval mode and the rows that lead to every other page,
  // and the pages Window and startup, Commands, Privacy and web, and For
  // developers. What they hold: the engine's approval mode, kept by the engine; what closing
  // the window does and whether Galamay starts in the tray, kept in
  // desktop-prefs.json; whether Windows starts Galamay,
  // kept by Windows; the keys; and the facts about this copy of Galamay.
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import { SETTINGS_PLACES } from '../lib/places.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import type { ApprovalMode, CloseWindow } from '../lib/types.ts';
  import { EVERY_MODE, MODES, asksFirst } from '../lib/modes.ts';
  import ModeConfirm from './ModeConfirm.svelte';
  import AccessSettings from './AccessSettings.svelte';
  import CommandRules from './CommandRules.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import ExtraToolsSettings from './ExtraToolsSettings.svelte';
  import ToolServerBlock from './ToolServerBlock.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import InstructionFiles from './InstructionFiles.svelte';
  import { refocus } from '../lib/focus.ts';
  import { CONTROL_MODE_WORDS, CONTROL_WORDS, SAFETY_WORDS, WEB_WORDS } from '../lib/text.ts';
  import type { ProcessSettings } from '../lib/types.ts';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, go, part }: { app: AppState; go?: (s: Screen) => void; part?: Screen } = $props();

  /** The titles of the pages made from this screen. */
  const TITLES: Partial<Record<Screen, string>> = Object.fromEntries(SETTINGS_PLACES.map((p) => [p.id, p.label]));
  /** Without a part, every part is shown. */
  const shows = (id: Screen): boolean => part === undefined || part === id;
  const running = $derived(app.runningProcesses.length);

  const CHOICES: { value: CloseWindow; label: string; detail: string }[] = [
    { value: 'ask', label: tr('Ask every time'), detail: tr('Choose between the tray and quitting each time you close the window.') },
    {
      value: 'tray',
      label: tr('Keep running in the tray'),
      detail: tr('The window closes and Galamay stays connected. Open it again from the tray icon, or by starting Galamay again.'),
    },
    {
      value: 'quit',
      label: tr('Quit Galamay'),
      detail: tr('Galamay stops. The extension cannot reach it until you start Galamay again.'),
    },
  ];

  // Shows the choice as soon as it is made; goes back if it could not be saved.
  let picked = $derived(app.closeWindow);
  let error = $state<string | null>(null);
  let startError = $state<string | null>(null);
  let notifyError = $state<string | null>(null);
  let attachError = $state<string | null>(null);
  let modeError = $state<string | null>(null);
  /** A raise waiting for its confirmation. */
  let raising = $state<ApprovalMode | null>(null);
  const modeBusy = $derived(app.busy.has('mode'));
  const modeRadios: Record<string, HTMLInputElement | undefined> = {};

  async function pickMode(e: Event, to: ApprovalMode): Promise<void> {
    const from = app.mode;
    if (from === null) return;
    modeError = null;
    if (asksFirst(from, to, app.waitingCount)) {
      // The radio shows the mode in force until the raise is confirmed.
      (e.currentTarget as HTMLInputElement).checked = false;
      showMode(from);
      raising = to;
      return;
    }
    const r = await app.setMode(to);
    if (!r.ok) modeError = r.error.message;
    showMode(app.mode);
  }

  /** The radios show this mode. They are gone when the answer came after the page was left. */
  function showMode(mode: ApprovalMode | null): void {
    for (const m of MODES) {
      const radio = modeRadios[m.value];
      if (radio) radio.checked = m.value === mode;
    }
  }

  function closeRaise(raised: boolean): void {
    const to = raising;
    raising = null;
    const back = modeRadios[raised && to ? to : (app.mode ?? 'manual')];
    if (back) {
      if (raised) back.checked = true;
      back.focus();
    }
  }
  const busy = $derived(app.busy.has('settings'));

  // A box shows what was saved: when saving fails it goes back.
  async function toggle(
    e: Event,
    set: (on: boolean) => ReturnType<AppState['setStartInTray']>,
    saved: () => boolean,
    failed: (message: string | null) => void = (m) => (startError = m),
  ): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    failed(null);
    const r = await set(box.checked);
    box.checked = saved();
    if (!r.ok) failed(r.error.message);
  }

  // Safety: whether values that look like secrets are masked. Turning it off asks first.
  let safetyError = $state<string | null>(null);
  let maskAsk = $state(false);
  let maskBox = $state<HTMLInputElement | null>(null);

  function changeMask(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    if (box.checked) {
      void toggle(e, (on) => app.setSafetySettings({ mask_secrets: on }), () => app.safetySettings?.mask_secrets ?? true, (m) => (safetyError = m));
      return;
    }
    // The box shows what is in force until the question is answered.
    box.checked = true;
    safetyError = null;
    maskAsk = true;
  }

  async function turnMaskingOff(): Promise<void> {
    const r = await app.setSafetySettings({ mask_secrets: false });
    maskAsk = false;
    safetyError = r.ok ? null : r.error.message;
    refocus(() => maskBox);
  }

  // Web access: whether the web tools exist, local addresses, the hosts Auto mode may call without asking, and where searches go.
  const web = $derived(app.webSettings);
  let webError = $state<string | null>(null);
  let localAsk = $state(false);
  let localBox = $state<HTMLInputElement | null>(null);
  let readText = $state<string | null>(null);
  let writeText = $state<string | null>(null);
  const hostLines = (s: string): string[] => s.split(/\r?\n/u).map((l) => l.trim()).filter((l) => l !== '');

  function changeLocal(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    if (!box.checked) {
      void toggle(e, (on) => app.setWebSettings({ allow_local: on }), () => app.webSettings?.allow_local ?? false, (m) => (webError = m));
      return;
    }
    // The box shows what is in force until the question is answered.
    box.checked = false;
    webError = null;
    localAsk = true;
  }

  async function allowLocal(): Promise<void> {
    const r = await app.setWebSettings({ allow_local: true });
    localAsk = false;
    webError = r.ok ? null : r.error.message;
    refocus(() => localBox);
  }

  async function saveHosts(): Promise<void> {
    if (!web) return;
    const r = await app.setWebSettings({
      read_hosts: hostLines(readText ?? web.read_hosts.join('\n')),
      write_hosts: hostLines(writeText ?? web.write_hosts.join('\n')),
    });
    webError = r.ok ? null : r.error.message;
    if (r.ok) {
      readText = null;
      writeText = null;
    }
  }

  // Where searches go. SearXNG is in force only once an address is saved, so
  // picking it with no address shows the field first.
  let searxPicked = $state(false);
  let searxText = $state<string | null>(null);
  let duckBox = $state<HTMLInputElement | null>(null);
  let searxBox = $state<HTMLInputElement | null>(null);
  const searchSource = $derived(searxPicked ? 'searxng' : (web?.search_source ?? 'duckduckgo'));
  const searxAddress = $derived(searxText ?? web?.searxng_url ?? '');

  /** The buttons show what was chosen, also after a save that failed. */
  function syncSearch(): void {
    if (duckBox) duckBox.checked = searchSource === 'duckduckgo';
    if (searxBox) searxBox.checked = searchSource === 'searxng';
  }

  async function searchWithDefault(): Promise<void> {
    webError = null;
    searxPicked = false;
    searxText = null;
    if (web && web.search_source !== 'duckduckgo') {
      const r = await app.setWebSettings({ search_source: 'duckduckgo' });
      webError = r.ok ? null : r.error.message;
    }
    syncSearch();
  }

  function pickSearx(): void {
    webError = null;
    if (searxAddress.trim() === '') searxPicked = true;
    else void saveSearx();
  }

  async function saveSearx(): Promise<void> {
    if (searxAddress.trim() === '') return;
    const r = await app.setWebSettings({ search_source: 'searxng', searxng_url: searxAddress.trim() });
    webError = r.ok ? null : r.error.message;
    searxPicked = !r.ok;
    if (r.ok) searxText = null;
    syncSearch();
  }

  // For developers: the control server, and whether a program may send messages into chats. Both ask first when turned on.
  const control = $derived(app.control);
  const controlBusy = $derived(app.busy.has('control'));
  let controlError = $state<string | null>(null);
  let controlNote = $state<string | null>(null);
  let controlAsk = $state<'on' | 'send' | null>(null);
  let controlBox = $state<HTMLInputElement | null>(null);
  let sendBox = $state<HTMLInputElement | null>(null);
  let tokenShown = $state(false);
  /** The token hidden: the same number of dots whatever the token is. */
  const DOTS = '\u2022'.repeat(24);

  function changeControl(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    controlError = null;
    controlNote = null;
    if (box.checked) {
      box.checked = false;
      controlAsk = 'on';
      return;
    }
    void turnControlOff(box);
  }

  async function turnControlOff(box: HTMLInputElement): Promise<void> {
    const hadSending = control?.allow_send === true;
    const r = await app.setControlSettings({ enabled: false, allow_send: false });
    box.checked = control?.enabled ?? false;
    if (r.ok) {
      tokenShown = false;
      controlNote = hadSending ? CONTROL_WORDS.turnedOffSending : CONTROL_WORDS.turnedOff;
    } else {
      controlError = r.error.message;
    }
  }

  async function turnControlOn(): Promise<void> {
    const r = await app.setControlSettings({ enabled: true, allow_send: false });
    controlAsk = null;
    tokenShown = false;
    controlError = r.ok ? null : r.error.message;
    refocus(() => controlBox);
  }

  function changeSend(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    controlError = null;
    controlNote = null;
    if (box.checked) {
      box.checked = false;
      controlAsk = 'send';
      return;
    }
    void toggle(e, (on) => app.setControlSettings({ allow_send: on }), () => app.control?.allow_send ?? false, (m) => (controlError = m));
  }

  async function allowSending(): Promise<void> {
    const r = await app.setControlSettings({ allow_send: true });
    controlAsk = null;
    controlError = r.ok ? null : r.error.message;
    refocus(() => sendBox);
  }

  const KEYS: { keys: string; does: string }[] = [
    { keys: tr('Ctrl+1 to Ctrl+6'), does: tr('Open Home, Pairing, Folders, Approvals, History or Settings') },
    { keys: 'Ctrl+7, Ctrl+8, Ctrl+9', does: tr('Open Processes, Help or About') },
    { keys: 'Tab, Shift+Tab', does: tr('Move to the next or the previous control') },
    { keys: tr('Enter or Space'), does: tr('Press the button that has the focus') },
    { keys: tr('Hold Enter or Space'), does: tr('Allow a delete or a replacement, which needs a held press') },
    { keys: 'Escape', does: tr('Close an open question without answering it, as Cancel does') },
  ];

  // Commands: kept by the engine in process-settings.json.
  let procError = $state<string | null>(null);
  let procNote = $state<string | null>(null);
  let clearing = $state(false);
  let clearButton = $state<HTMLButtonElement | null>(null);
  const procBusy = $derived(app.busy.has('process-settings'));
  const ps = $derived(app.processSettings);
  let waitText = $state('');
  $effect(() => {
    if (ps) waitText = String(ps.max_wait_secs);
  });

  async function setProc(change: Partial<ProcessSettings>): Promise<void> {
    procError = null;
    procNote = null;
    const r = await app.setProcessSettings(change);
    if (!r.ok) procError = r.error.message;
  }

  async function setWait(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const n = Number(waitText);
    if (!Number.isInteger(n) || n < 60 || n > 3600) {
      procError = tr('The longest wait is a whole number of seconds from 60 to 3,600.');
      return;
    }
    await setProc({ max_wait_secs: n });
    if (!procError) procNote = tr('A command in the foreground can now wait up to {seconds} seconds.', { seconds: n });
  }

  async function clearLogs(): Promise<void> {
    const r = await app.clearProcessLogs();
    clearing = false;
    refocus(() => clearButton);
    if (r.ok) {
      procError = null;
      procNote = trn(r.files, '{n} log file was deleted.', '{n} log files were deleted.');
    } else {
      procError = r.error.message;
    }
  }

  async function choose(value: CloseWindow): Promise<void> {
    picked = value;
    error = null;
    const r = await app.setCloseWindow(value);
    if (!r.ok) {
      picked = app.closeWindow;
      error = r.error.message;
    }
  }
</script>

<section aria-labelledby="settings-title" class="screen" data-testid="settings">
  <h1 id="settings-title" class="display d2">{TITLES[part ?? 'settings'] ?? tr('Settings')}</h1>

  {#if shows('settings')}
  <fieldset class="choices" disabled={modeBusy || app.mode === null} data-testid="mode-choices">
    <legend class="display d1">{tr('Approval mode')}</legend>
    <p class="muted sm">{tr('Which changes a chat may make without asking you first.')}</p>
    {#each MODES as m (m.value)}
      <label class="choice">
        <input
          type="radio"
          name="approval-mode"
          value={m.value}
          checked={app.mode === m.value}
          data-testid={`mode-${m.value}`}
          bind:this={modeRadios[m.value]}
          onchange={(e) => void pickMode(e, m.value)}
        />
        <span><span class="strong">{m.label}</span> <span class="muted">{m.short}</span></span>
      </label>
    {/each}
    <p class="muted sm">{EVERY_MODE}</p>
    <details class="exact" data-testid="mode-rules">
      <summary class="strong">{tr('The exact rules')}</summary>
      <dl class="facts">
        {#each MODES as m (m.value)}
          <div><dt>{m.label}</dt><dd>{m.does}</dd></div>
        {/each}
      </dl>
    </details>
    {#if app.mode === null}<p class="muted sm">{tr("The mode can be changed while Galamay's engine runs.")}</p>{/if}
    {#if app.modeNote}<p class="sm muted" role="status" data-testid="settings-mode-note">{app.modeNote}</p>{/if}
  </fieldset>
  {#if modeError}<Alert kind="failed" text={say(modeError)} ondismiss={() => (modeError = null)} testid="mode-error" />{/if}
  {#if raising}<ModeConfirm {app} to={raising} onclose={closeRaise} />{/if}

  <ul class="places">
    {#each SETTINGS_PLACES as p (p.id)}
      <li>
        <button type="button" class="place-row row-btn" data-testid={`tab-${p.id}`} onclick={() => go?.(p.id)}>
          <Glyph name={p.glyph} size={24} />
          <span class="words"><span class="strong">{p.label}</span> <span class="muted sm">{p.detail}</span></span>
          {#if p.id === 'processes' && running > 0}
            <span class="count" data-palette="running" data-testid="processes-count" aria-label={trn(running, '{n} running', '{n} running')}>{running}</span>
          {/if}
          <span class="chev muted"><Glyph name="expand" size={16} /></span>
        </button>
      </li>
    {/each}
  </ul>
  {/if}
  {#if shows('general')}
  <fieldset class="choices sub" disabled={busy}>
    <legend class="display d1">{tr('When you close the window')}</legend>
    {#each CHOICES as c (c.value)}
      <label class="choice">
        <input
          type="radio"
          name="close-window"
          value={c.value}
          checked={picked === c.value}
          data-testid={`close-window-${c.value}`}
          onchange={() => void choose(c.value)}
        />
        <span><span class="strong">{c.label}</span> <span class="muted">{c.detail}</span></span>
      </label>
    {/each}
    <p class="muted sm">{tr("While Galamay's engine is not running, closing the window always quits.")}</p>
  </fieldset>
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="settings-error" />{/if}

  <fieldset class="boxes" disabled={busy}>
    <legend class="display d1">{tr('When you sign in')}</legend>
    <label class="box">
      <input type="checkbox" checked={app.startAtLogin} data-testid="start-at-login" onchange={(e) => void toggle(e, (on) => app.setStartAtLogin(on), () => app.startAtLogin)} />
      <span>
        <span class="strong">{tr('Start Galamay when you sign in to your computer')}</span>
        <span class="muted">{tr('Your browser can then connect without you opening Galamay first.')}</span>
      </span>
    </label>
    <label class="box">
      <input type="checkbox" checked={app.startInTray} data-testid="start-in-tray" onchange={(e) => void toggle(e, (on) => app.setStartInTray(on), () => app.startInTray)} />
      <span>
        <span class="strong">{tr('Start in the tray')}</span>
        <span class="muted">{tr('When Galamay starts this way, the window stays closed and Galamay waits in the tray. It opens if Galamay could not start.')}</span>
      </span>
    </label>
  </fieldset>
  {#if startError}<Alert kind="failed" text={say(startError)} ondismiss={() => (startError = null)} testid="start-error" />{/if}

  <fieldset class="boxes" disabled={busy}>
    <legend class="display d1">{tr('While the window is closed')}</legend>
    <label class="box">
      <input
        type="checkbox"
        checked={app.notifyWhenHidden}
        data-testid="notify-when-hidden"
        onchange={(e) =>
          void toggle(
            e,
            (on) => app.setNotifyWhenHidden(on),
            () => app.notifyWhenHidden,
            (m) => (notifyError = m),
          )}
      />
      <span>
        <span class="strong">{tr('Tell me when changes wait for my answer')}</span>
        <span class="muted">{tr('A notification says how many, never which files. Click it to open Approvals.')}</span>
      </span>
    </label>
  </fieldset>
  {#if notifyError}<Alert kind="failed" text={say(notifyError)} ondismiss={() => (notifyError = null)} testid="notify-error" />{/if}

  <h2 class="display d1 sub">{tr('Keyboard')}</h2>
  <dl class="facts keys" data-testid="settings-keys">
    {#each KEYS as k (k.keys)}
      <div>
        <dt class="mono sm">{k.keys}</dt>
        <dd>{k.does}</dd>
      </div>
    {/each}
  </dl>

  <h2 class="display d1 sub">{tr('About')}</h2>
  <dl class="facts">
    <div>
      <dt class="muted">{tr('Version')}</dt>
      <dd data-testid="settings-version">{tr('Galamay {appVersion}', { appVersion: app.appVersion })}</dd>
    </div>
    <div>
      <dt class="muted">{tr('Data folder')}</dt>
      <dd data-testid="settings-data-dir"><PathText value={app.dataDir} raw copy={tr('Copy the data folder path')} copyTestid="data-dir-copy" /></dd>
    </div>
  </dl>

  {/if}
  {#if shows('commands')}
  <fieldset class="choices sub" disabled={procBusy || !ps} data-testid="commands-settings">
    <legend class="visually-hidden">{tr('Commands')}</legend>
    {#if !ps}<p class="muted sm">{tr("These can be changed while Galamay's engine runs.")}</p>{/if}
    <p class="strong lead">{tr('When Galamay quits')}</p>
    <label class="choice">
      <input type="radio" name="on-quit" data-testid="on-quit-stop" checked={ps?.on_quit !== 'leave_running'} onchange={() => void setProc({ on_quit: 'stop' })} />
      <span><span class="strong">{tr("Stop the AI's processes")}</span> <span class="muted">{tr('Everything the AI started stops with Galamay.')}</span></span>
    </label>
    <label class="choice">
      <input type="radio" name="on-quit" data-testid="on-quit-leave" checked={ps?.on_quit === 'leave_running'} onchange={() => void setProc({ on_quit: 'leave_running' })} />
      <span
        ><span class="strong">{tr('Leave background processes running')}</span>
        <span class="muted"
          >{tr("Background processes started from now on keep running after Galamay quits. Galamay then can no longer stop them, watch them or show their output; only your system's own task manager can.")}</span
        ></span
      >
    </label>
    <p class="strong lead">{tr('Local time in results')}</p>
    <label class="choice">
      <input type="radio" name="local-time" data-testid="local-time-on" checked={ps?.local_time !== 'off'} onchange={() => void setProc({ local_time: 'while_commands_on' })} />
      <span><span class="strong">{tr('While commands are on')}</span> <span class="muted">{tr('Results tell the AI your local time and time zone while commands are on for a folder.')}</span></span>
    </label>
    <label class="choice">
      <input type="radio" name="local-time" data-testid="local-time-off" checked={ps?.local_time === 'off'} onchange={() => void setProc({ local_time: 'off' })} />
      <span><span class="strong">{tr('Never')}</span> <span class="muted">{tr('The AI is not told your local time or time zone.')}</span></span>
    </label>
    <p class="strong lead">{tr('Process logs')}</p>
    <label class="choice">
      <input type="radio" name="logs" data-testid="logs-seven-days" checked={ps?.log_retention !== 'forever'} onchange={() => void setProc({ log_retention: 'seven_days' })} />
      <span><span class="strong">{tr('Keep for 7 days')}</span> <span class="muted">{tr('A log is deleted 7 days after it was last written.')}</span></span>
    </label>
    <label class="choice">
      <input type="radio" name="logs" data-testid="logs-forever" checked={ps?.log_retention === 'forever'} onchange={() => void setProc({ log_retention: 'forever' })} />
      <span><span class="strong">{tr('Keep until cleared')}</span> <span class="muted">{tr('Logs stay until you clear them; size limits still apply.')}</span></span>
    </label>
  </fieldset>
  {#if ps}
    {#if clearing}
      <Confirm
        question={tr('Delete the logs of every process that is not running?')}
        confirmLabel={tr('Delete the logs')}
        busy={app.busy.has('clear-logs')}
        testid="clear-logs-confirm"
        onconfirm={() => void clearLogs()}
        oncancel={() => {
          clearing = false;
          refocus(() => clearButton);
        }}
      >
        {tr('Their output can then no longer be read, here or by the AI. Logs of running processes are kept.')}
      </Confirm>
    {:else}
      <div>
        <button type="button" class="btn btn-outline" data-testid="clear-logs" bind:this={clearButton} onclick={() => (clearing = true)}>{tr('Clear now')}</button>
      </div>
    {/if}
    <form class="wait sm" novalidate onsubmit={(e) => void setWait(e)}>
      <label
        ><Tr text={'<b>Longest wait for a command</b> {field} seconds'}>
          {#snippet b(words)}<span class="strong">{words}</span>{/snippet}
          {#snippet field()}<input type="number" min="60" max="3600" step="1" bind:value={waitText} data-testid="max-wait" disabled={procBusy} />{/snippet}
        </Tr></label
      >
      <button type="submit" class="text-btn" data-testid="max-wait-save" disabled={procBusy}>{tr('Save')}</button>
      <span class="muted">{tr('From 60 to 3,600. How long Galamay may wait for a command in the foreground before the AI gets its result.')}</span>
    </form>
  {/if}
  {#if procError}<Alert kind="failed" text={say(procError)} ondismiss={() => (procError = null)} testid="commands-settings-error" />{/if}
  {#if procNote && !procError}<Alert kind="done" text={say(procNote)} ondismiss={() => (procNote = null)} testid="commands-settings-note" />{/if}

  <CommandRules {app} />
  {/if}
  {#if shows('privacy')}
  <fieldset class="boxes" disabled={app.busy.has('attachments') || !app.attachmentSettings} data-testid="attachment-settings">
    <legend class="display d1">{tr('Attachments')}</legend>
    <label class="box">
      <input
        type="checkbox"
        data-testid="long-results-as-file"
        checked={app.attachmentSettings?.long_results_as_file ?? false}
        onchange={(e) => void toggle(e, (on) => app.setAttachmentSettings({ long_results_as_file: on }), () => app.attachmentSettings?.long_results_as_file ?? false, (m) => (attachError = m))}
      />
      <span>
        <span class="strong">{tr('Send long results as an attached text file')}</span>
        <span class="muted">{tr("Otherwise a long result stays text the AI reads in parts. Attachments may count against the chat site's upload limits.")}</span>
      </span>
    </label>
    <label class="box">
      <input
        type="checkbox"
        data-testid="ai-attachments"
        checked={app.attachmentSettings?.ai_attachments ?? true}
        onchange={(e) => void toggle(e, (on) => app.setAttachmentSettings({ ai_attachments: on }), () => app.attachmentSettings?.ai_attachments ?? true, (m) => (attachError = m))}
      />
      <span>
        <span class="strong">{tr('Let the AI attach files to the chat')}</span>
        <span class="muted"
          >{tr("Files a tool returned, only after you allowed that call. Attachments may count against the chat site's upload limits.")}</span
        >
      </span>
    </label>
  </fieldset>
  {#if attachError}<Alert kind="failed" text={say(attachError)} ondismiss={() => (attachError = null)} testid="attach-error" />{/if}

  <fieldset class="boxes" disabled={app.busy.has('safety') || !app.safetySettings || maskAsk} data-testid="safety-settings">
    <legend class="display d1">{tr('Safety')}</legend>
    <label class="box">
      <input
        type="checkbox"
        data-testid="mask-secrets"
        bind:this={maskBox}
        checked={app.safetySettings?.mask_secrets ?? true}
        onchange={changeMask}
      />
      <span>
        <span class="strong">{SAFETY_WORDS.label}</span>
        <span class="muted" data-testid="mask-secrets-help">{SAFETY_WORDS.help}</span>
      </span>
    </label>
    <label class="box">
      <input
        type="checkbox"
        data-testid="pause-on-model-change"
        checked={app.safetySettings?.pause_on_model_change ?? false}
        onchange={(e) =>
          void toggle(e, (on) => app.setSafetySettings({ pause_on_model_change: on }), () => app.safetySettings?.pause_on_model_change ?? false, (m) => (safetyError = m))}
      />
      <span>
        <span class="strong">{SAFETY_WORDS.modelLabel}</span>
        <span class="muted" data-testid="pause-on-model-change-help">{SAFETY_WORDS.modelHelp}</span>
      </span>
    </label>
  </fieldset>
  {#if maskAsk}
    <Confirm
      question={SAFETY_WORDS.offQuestion}
      confirmLabel={SAFETY_WORDS.offConfirm}
      busy={app.busy.has('safety')}
      testid="mask-off-confirm"
      onconfirm={() => void turnMaskingOff()}
      oncancel={() => {
        maskAsk = false;
        refocus(() => maskBox);
      }}
    >
      {SAFETY_WORDS.offDetail}
    </Confirm>
  {/if}
  {#if safetyError}<Alert kind="failed" text={say(safetyError)} ondismiss={() => (safetyError = null)} testid="safety-error" />{/if}

  <AccessSettings {app} />
  <fieldset class="boxes" disabled={app.busy.has('safety') || !app.safetySettings} data-testid="notes-settings">
    <legend class="display d1">{tr('Folder notes')}</legend>
    <label class="box">
      <input
        type="checkbox"
        data-testid="notes-in-new-chats"
        checked={app.safetySettings?.notes_in_new_chats ?? true}
        onchange={(e) => void toggle(e, (on) => app.setSafetySettings({ notes_in_new_chats: on }), () => app.safetySettings?.notes_in_new_chats ?? true, (m) => (safetyError = m))}
      />
      <span>
        <span class="strong">{tr('Show my notes to the AI at the start of a new chat')}</span>
        <span class="muted" data-testid="notes-in-new-chats-help"
          >{tr('The notes you keep for your granted folders are put once, with the first instructions of a new chat, marked as your notes. With this off the AI can still read them when it asks.')}</span
        >
      </span>
    </label>
  </fieldset>

  <InstructionFiles {app} />

  <fieldset class="boxes" disabled={app.busy.has('web') || !web || localAsk} data-testid="web-settings">
    <legend class="display d1">{WEB_WORDS.legend}</legend>
    <label class="box">
      <input
        type="checkbox"
        data-testid="web-enabled"
        checked={web?.enabled ?? true}
        onchange={(e) => void toggle(e, (on) => app.setWebSettings({ enabled: on }), () => app.webSettings?.enabled ?? true, (m) => (webError = m))}
      />
      <span>
        <span class="strong">{WEB_WORDS.label}</span>
        <span class="muted" data-testid="web-enabled-help">{WEB_WORDS.help}</span>
      </span>
    </label>
    <label class="box">
      <input type="checkbox" data-testid="web-allow-local" bind:this={localBox} checked={web?.allow_local ?? false} onchange={changeLocal} />
      <span>
        <span class="strong">{WEB_WORDS.localLabel}</span>
        <span class="muted">{WEB_WORDS.localHelp}</span>
      </span>
    </label>
    <label class="hosts">
      <span class="strong">{WEB_WORDS.readLabel}</span>
      <textarea rows="3" data-testid="web-read-hosts" value={readText ?? web?.read_hosts.join('\n') ?? ''} oninput={(e) => (readText = e.currentTarget.value)}></textarea>
    </label>
    <label class="hosts">
      <span class="strong">{WEB_WORDS.writeLabel}</span>
      <textarea rows="3" data-testid="web-write-hosts" value={writeText ?? web?.write_hosts.join('\n') ?? ''} oninput={(e) => (writeText = e.currentTarget.value)}></textarea>
    </label>
    <p class="sm muted">{WEB_WORDS.hostHelp}</p>
    <div>
      <button type="button" class="btn btn-outline" data-testid="web-hosts-save" disabled={readText === null && writeText === null} onclick={() => void saveHosts()}>{tr('Save hosts')}</button>
    </div>
    <p class="strong search-title">{WEB_WORDS.searchLegend}</p>
    <label class="box">
      <input type="radio" name="web-search-source" data-testid="web-search-duckduckgo" bind:this={duckBox} checked={searchSource === 'duckduckgo'} onchange={() => void searchWithDefault()} />
      <span>
        <span class="strong">{WEB_WORDS.duckLabel}</span>
        <span class="muted">{WEB_WORDS.duckHelp}</span>
      </span>
    </label>
    <label class="box">
      <input type="radio" name="web-search-source" data-testid="web-search-searxng" bind:this={searxBox} checked={searchSource === 'searxng'} onchange={pickSearx} />
      <span>
        <span class="strong">{WEB_WORDS.searxLabel}</span>
        <span class="muted">{WEB_WORDS.searxHelp}</span>
      </span>
    </label>
    {#if searchSource === 'searxng'}
      <label class="hosts">
        <span class="strong">{WEB_WORDS.searxUrlLabel}</span>
        <!-- i18n: same -->
        <input
          type="url"
          autocomplete="off"
          spellcheck="false"
          placeholder="https://search.example.org"
          data-testid="web-search-url"
          value={searxAddress}
          oninput={(e) => (searxText = e.currentTarget.value)}
          onkeydown={(e) => {
            if (e.key === 'Enter') void saveSearx();
          }}
        />
      </label>
      {#if searxPicked && web?.search_source !== 'searxng'}<p class="sm muted" data-testid="web-search-unsaved">{WEB_WORDS.searxUnsaved}</p>{/if}
      <div>
        <button type="button" class="btn btn-outline" data-testid="web-search-save" disabled={searxAddress.trim() === '' || (searxText === null && !searxPicked)} onclick={() => void saveSearx()}>{WEB_WORDS.searxSave}</button>
      </div>
    {/if}
  </fieldset>
  {#if localAsk}
    <Confirm
      question={WEB_WORDS.localQuestion}
      confirmLabel={WEB_WORDS.localConfirm}
      busy={app.busy.has('web')}
      testid="web-local-confirm"
      onconfirm={() => void allowLocal()}
      oncancel={() => {
        localAsk = false;
        refocus(() => localBox);
      }}
    >
      {WEB_WORDS.localDetail}
    </Confirm>
  {/if}
  {#if webError}<Alert kind="failed" text={say(webError)} ondismiss={() => (webError = null)} testid="web-error" />{/if}

  {/if}
  {#if shows('developers')}
  <ExtraToolsSettings {app} />
  <ToolServerBlock {app} />

  <fieldset class="boxes" data-testid="control-settings">
    <legend class="display d1">{tr('Control server')}</legend>
    <label class="box">
      <input
        type="checkbox"
        data-testid="control-server"
        bind:this={controlBox}
        checked={control?.enabled ?? false}
        disabled={controlBusy || !control || controlAsk !== null}
        onchange={changeControl}
      />
      <span>
        <span class="strong">{CONTROL_WORDS.label}</span>
        <span class="muted" data-testid="control-server-help">{CONTROL_WORDS.help}</span>
      </span>
    </label>
    {#if control?.enabled && control.endpoint}
      {@const endpoint = control.endpoint}
      <dl class="facts endpoint" data-testid="control-endpoint">
        <div>
          <dt class="muted">{CONTROL_WORDS.address}</dt>
          <dd>
            <span class="mono untrusted-path" data-testid="control-address">{endpoint.url}</span>
            <CopyButton text={endpoint.url} what={tr("Copy the control server's address")} testid="control-address-copy" />
          </dd>
        </div>
        <div>
          <dt class="muted">{CONTROL_WORDS.token}</dt>
          <dd>
            <span class="mono" data-testid="control-token">{tokenShown ? endpoint.token : DOTS}</span>
            <button
              type="button"
              class="text-btn sm"
              data-testid="control-token-toggle"
              aria-pressed={tokenShown}
              onclick={() => (tokenShown = !tokenShown)}>{tokenShown ? tr('Hide') : tr('Show')}</button
            >
            <CopyButton text={endpoint.token} what={tr("Copy the control server's token")} testid="control-token-copy" />
          </dd>
        </div>
      </dl>
      <p class="muted sm" data-testid="control-token-note">{CONTROL_WORDS.tokenChanges}</p>
    {/if}
    <label class="box">
      <input
        type="checkbox"
        data-testid="control-send"
        bind:this={sendBox}
        checked={control?.allow_send ?? false}
        disabled={controlBusy || !control?.enabled || controlAsk !== null}
        onchange={changeSend}
      />
      <span>
        <span class="strong">{CONTROL_WORDS.sendLabel}</span>
        <span class="muted" data-testid="control-send-help">{CONTROL_WORDS.sendHelp}</span>
      </span>
    </label>
    <label class="box">
      <input
        type="checkbox"
        data-testid="control-mode-switch"
        checked={control?.allow_mode_switch ?? true}
        disabled={controlBusy || !control?.enabled || controlAsk !== null}
        onchange={(e) => void toggle(e, (on) => app.setControlSettings({ allow_mode_switch: on }), () => app.control?.allow_mode_switch ?? true, (m) => (controlError = m))}
      />
      <span>
        <span class="strong">{CONTROL_MODE_WORDS.label}</span>
        <span class="muted" data-testid="control-mode-switch-help">{CONTROL_MODE_WORDS.help}</span>
      </span>
    </label>
  </fieldset>
  {#if controlAsk === 'on'}
    <Confirm
      question={CONTROL_WORDS.onQuestion}
      confirmLabel={CONTROL_WORDS.onConfirm}
      busy={controlBusy}
      testid="control-on-confirm"
      onconfirm={() => void turnControlOn()}
      oncancel={() => {
        controlAsk = null;
        refocus(() => controlBox);
      }}
    >
      {CONTROL_WORDS.onDetail}
    </Confirm>
  {:else if controlAsk === 'send'}
    <Confirm
      question={CONTROL_WORDS.sendQuestion}
      confirmLabel={CONTROL_WORDS.sendConfirm}
      busy={controlBusy}
      testid="control-send-confirm"
      onconfirm={() => void allowSending()}
      oncancel={() => {
        controlAsk = null;
        refocus(() => sendBox);
      }}
    >
      {CONTROL_WORDS.sendDetail}
    </Confirm>
  {/if}
  {#if controlError}<Alert kind="failed" text={say(controlError)} ondismiss={() => (controlError = null)} testid="control-error" />{/if}
  {#if controlNote && !controlError}<Alert kind="note" text={controlNote} ondismiss={() => (controlNote = null)} testid="control-note" />{/if}
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .exact > summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .places {
    list-style: none;
    margin: var(--gm-space-3) 0 0;
    padding: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .place-row {
    display: flex;
    align-items: center;
    gap: var(--gm-space-5);
    width: 100%;
    min-height: 64px;
    padding: var(--gm-space-3) var(--gm-space-3);
    border: 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
    background: none;
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--gm-dur-tap) var(--gm-ease-reach),
      padding-left var(--gm-dur-reach) var(--gm-ease-reach);
  }

  .place-row:hover {
    background: var(--gm-sunk);
    padding-left: var(--gm-space-5);
  }

  .words {
    display: grid;
    flex: 1;
    min-width: 0;
  }

  .chev {
    display: grid;
    transform: rotate(-90deg);
  }

  .count {
    display: inline-grid;
    place-items: center;
    min-width: var(--gm-chip-height);
    height: var(--gm-chip-height);
    padding: 0 var(--gm-space-2);
    border-radius: var(--gm-radius-sm);
    background: var(--st-bg);
    color: var(--st-fg);
    font-size: var(--gm-size-xs);
    font-weight: var(--gm-weight-strong);
  }

  .wait {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  .wait input {
    width: 6rem;
  }

  .choices {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  .choices legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .choices .lead:not(legend + .lead) {
    margin-top: var(--gm-space-4);
  }

  .choice {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    cursor: pointer;
  }

  .choice:has(input:checked) {
    background: var(--gm-sunk);
    border-color: var(--gm-keyline);
  }

  .sub {
    margin-top: var(--gm-space-4);
  }

  .boxes {
    border: 0;
    margin: var(--gm-space-4) 0 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  .boxes legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .box {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .box > span {
    display: grid;
  }

  .hosts {
    display: grid;
    gap: var(--gm-space-2);
  }

  .search-title {
    margin: var(--gm-space-3) 0 0;
  }

  .endpoint dd {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
  }

  .facts {
    margin: 0;
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .facts > div {
    display: grid;
    grid-template-columns: 160px minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  dt,
  dd {
    margin: 0;
  }

  dd {
    min-width: 0;
  }
</style>

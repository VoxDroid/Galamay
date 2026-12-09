<script lang="ts">
  // Settings: the engine's approval mode, kept by the engine; what closing
  // the window does and whether Galamay starts in the tray, kept in
  // desktop-prefs.json; whether Windows starts Galamay,
  // kept by Windows; the keys; and the facts about this copy of Galamay.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ApprovalMode, CloseWindow } from '../lib/types.ts';
  import { EVERY_MODE, MODES, asksFirst } from '../lib/modes.ts';
  import ModeConfirm from './ModeConfirm.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import PathText from '../lib/components/PathText.svelte';

  let { app }: { app: AppState } = $props();

  const CHOICES: { value: CloseWindow; label: string; detail: string }[] = [
    { value: 'ask', label: 'Ask every time', detail: 'Choose between the tray and quitting each time you close the window.' },
    {
      value: 'tray',
      label: 'Keep running in the tray',
      detail: 'The window closes and Galamay stays connected. Open it again from the tray icon.',
    },
    {
      value: 'quit',
      label: 'Quit Galamay',
      detail: 'Galamay stops. The extension cannot reach it until you start Galamay again.',
    },
  ];

  // Shows the choice as soon as it is made; goes back if it could not be saved.
  let picked = $derived(app.closeWindow);
  let error = $state<string | null>(null);
  let startError = $state<string | null>(null);
  let notifyError = $state<string | null>(null);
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
      const now = modeRadios[from];
      if (now) now.checked = true;
      raising = to;
      return;
    }
    const r = await app.setMode(to);
    if (!r.ok) modeError = r.error.message;
    for (const m of MODES) {
      const radio = modeRadios[m.value];
      if (radio) radio.checked = m.value === app.mode;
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

  const KEYS: { keys: string; does: string }[] = [
    { keys: 'Ctrl+1 to Ctrl+6', does: 'Open Status, Pairing, Folders, Approvals, History or Settings' },
    { keys: 'Tab, Shift+Tab', does: 'Move to the next or the previous control' },
    { keys: 'Enter or Space', does: 'Press the button that has the focus' },
    { keys: 'Hold Enter or Space', does: 'Allow a delete or a replacement, which needs a held press' },
    { keys: 'Escape', does: 'Close an open question without answering it, as Cancel does' },
  ];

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
  <h1 id="settings-title" class="display d2">Settings</h1>

  <fieldset class="choices" disabled={modeBusy || app.mode === null} data-testid="mode-choices">
    <legend class="display d1">Approval mode</legend>
    <p class="muted sm">Which changes a chat may make without asking you first.</p>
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
        <span><span class="strong">{m.label}</span> <span class="muted">{m.does}</span></span>
      </label>
    {/each}
    <p class="muted sm">{EVERY_MODE}</p>
    {#if app.mode === null}<p class="muted sm">The mode can be changed while Galamay's engine runs.</p>{/if}
    {#if app.modeNote}<p class="sm muted" role="status" data-testid="settings-mode-note">{app.modeNote}</p>{/if}
  </fieldset>
  {#if modeError}<Alert kind="failed" text={modeError} ondismiss={() => (modeError = null)} testid="mode-error" />{/if}
  {#if raising}<ModeConfirm {app} to={raising} onclose={closeRaise} />{/if}

  <fieldset class="choices sub" disabled={busy}>
    <legend class="display d1">When you close the window</legend>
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
    <p class="muted sm">While Galamay's engine is not running, closing the window always quits.</p>
  </fieldset>
  {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="settings-error" />{/if}

  <fieldset class="boxes" disabled={busy}>
    <legend class="display d1">When Windows starts</legend>
    <label class="box">
      <input type="checkbox" checked={app.startAtLogin} data-testid="start-at-login" onchange={(e) => void toggle(e, (on) => app.setStartAtLogin(on), () => app.startAtLogin)} />
      <span>
        <span class="strong">Start Galamay when you sign in to Windows</span>
        <span class="muted">Your browser can then connect without you opening Galamay first.</span>
      </span>
    </label>
    <label class="box">
      <input type="checkbox" checked={app.startInTray} data-testid="start-in-tray" onchange={(e) => void toggle(e, (on) => app.setStartInTray(on), () => app.startInTray)} />
      <span>
        <span class="strong">Start in the tray</span>
        <span class="muted">When Windows starts Galamay, the window stays closed and Galamay waits in the tray. It opens if Galamay could not start.</span>
      </span>
    </label>
  </fieldset>
  {#if startError}<Alert kind="failed" text={startError} ondismiss={() => (startError = null)} testid="start-error" />{/if}

  <fieldset class="boxes" disabled={busy}>
    <legend class="display d1">While the window is closed</legend>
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
        <span class="strong">Tell me when changes wait for my answer</span>
        <span class="muted">A Windows notification says how many, never which files. Click it to open Approvals.</span>
      </span>
    </label>
  </fieldset>
  {#if notifyError}<Alert kind="failed" text={notifyError} ondismiss={() => (notifyError = null)} testid="notify-error" />{/if}

  <h2 class="display d1 sub">Keyboard</h2>
  <dl class="facts keys" data-testid="settings-keys">
    {#each KEYS as k (k.keys)}
      <div>
        <dt class="mono sm">{k.keys}</dt>
        <dd>{k.does}</dd>
      </div>
    {/each}
  </dl>

  <h2 class="display d1 sub">About</h2>
  <dl class="facts">
    <div>
      <dt class="muted">Version</dt>
      <dd data-testid="settings-version">Galamay {app.appVersion}</dd>
    </div>
    <div>
      <dt class="muted">Data folder</dt>
      <dd data-testid="settings-data-dir"><PathText value={app.dataDir} raw copy="Copy the data folder path" copyTestid="data-dir-copy" /></dd>
    </div>
  </dl>
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .choices {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
    max-width: 640px;
  }

  .choices legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .choice {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3);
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
    max-width: 640px;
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

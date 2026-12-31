<script lang="ts">
  // Settings, General: the language and look, starting with the computer,
  // what closing the window does and the notification. What closing does and
  // the tray are kept in desktop-prefs.json; whether the computer starts
  // Galamay is kept by the system.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { CloseWindow } from '../lib/types.ts';
  import Alert from '../lib/components/Alert.svelte';
  import LookScreen from './LookScreen.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const CHOICES: { value: CloseWindow; label: string; detail: string }[] = [
    { value: 'tray', label: tr('Keep running in the tray'), detail: tr('Your browser stays connected.') },
    { value: 'quit', label: tr('Quit Galamay'), detail: tr('Chats cannot reach it until you start it again.') },
    { value: 'ask', label: tr('Ask every time'), detail: '' },
  ];

  // Shows the choice as soon as it is made; goes back if it could not be saved.
  let picked = $derived(app.closeWindow);
  let error = $state<string | null>(null);
  let startError = $state<string | null>(null);
  let notifyError = $state<string | null>(null);
  const busy = $derived(app.busy.has('settings'));

  // A box shows what was saved: when saving fails it goes back.
  async function toggle(
    e: Event,
    set: (on: boolean) => ReturnType<AppState['setStartInTray']>,
    saved: () => boolean,
    failed: (message: string | null) => void,
  ): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    failed(null);
    const r = await set(box.checked);
    box.checked = saved();
    if (!r.ok) failed(r.error.message);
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

<LookScreen {app} />

<fieldset class="boxes" disabled={busy}>
  <legend class="strong">{tr('Startup')}</legend>
  <label class="box">
    <input
      type="checkbox"
      checked={app.startAtLogin}
      data-testid="start-at-login"
      onchange={(e) => void toggle(e, (on) => app.setStartAtLogin(on), () => app.startAtLogin, (m) => (startError = m))}
    />
    <span>{tr('Start Galamay when you sign in to your computer')}</span>
  </label>
  <label class="box">
    <input
      type="checkbox"
      checked={app.startInTray}
      data-testid="start-in-tray"
      onchange={(e) => void toggle(e, (on) => app.setStartInTray(on), () => app.startInTray, (m) => (startError = m))}
    />
    <span>{tr('Start in the tray, with the window closed')}</span>
  </label>
</fieldset>
{#if startError}<Alert kind="failed" text={say(startError)} ondismiss={() => (startError = null)} testid="start-error" />{/if}

<fieldset class="choices" disabled={busy}>
  <legend class="strong">{tr('When you close the window')}</legend>
  {#each CHOICES as c (c.value)}
    <label class="choice">
      <input type="radio" name="close-window" value={c.value} checked={picked === c.value} data-testid={`close-window-${c.value}`} onchange={() => void choose(c.value)} />
      <span><span class="strong">{c.label}</span> <span class="muted">{c.detail}</span></span>
    </label>
  {/each}
</fieldset>
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="settings-error" />{/if}

<fieldset class="boxes" disabled={busy}>
  <legend class="strong">{tr('Notifications')}</legend>
  <label class="box">
    <input
      type="checkbox"
      checked={app.notifyWhenHidden}
      data-testid="notify-when-hidden"
      onchange={(e) => void toggle(e, (on) => app.setNotifyWhenHidden(on), () => app.notifyWhenHidden, (m) => (notifyError = m))}
    />
    <span>
      <span>{tr('Tell me what happens while the window is closed')}</span>
      <span class="muted sm">{tr('Requests that wait, and long tasks that ended or paused. Never a file name.')}</span>
    </span>
  </label>
</fieldset>
{#if notifyError}<Alert kind="failed" text={say(notifyError)} ondismiss={() => (notifyError = null)} testid="notify-error" />{/if}

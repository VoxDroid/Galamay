<script lang="ts">
  // Settings: what closing the window does, kept in desktop-prefs.json, and
  // the facts about this copy of Galamay.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { CloseWindow } from '../lib/types.ts';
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
  const busy = $derived(app.busy.has('settings'));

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

  <fieldset class="choices" disabled={busy}>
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

  <h2 class="display d1 sub">About</h2>
  <dl class="facts">
    <div>
      <dt class="muted">Version</dt>
      <dd data-testid="settings-version">Galamay {app.appVersion}</dd>
    </div>
    <div>
      <dt class="muted">Data folder</dt>
      <dd data-testid="settings-data-dir"><PathText value={app.dataDir} raw /></dd>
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

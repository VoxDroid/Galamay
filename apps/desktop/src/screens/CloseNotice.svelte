<script lang="ts">
  // The first time the user closes the window: Galamay keeps running in the
  // tray, and this says so once.
  import type { AppState } from '../lib/state.svelte.ts';
  import Mark from '../lib/components/Mark.svelte';

  let { app }: { app: AppState } = $props();

  let keep = $state<HTMLButtonElement | null>(null);
  $effect(() => {
    keep?.focus();
  });
</script>

<div class="scrim" role="presentation"></div>
<div class="notice raised reach" role="alertdialog" aria-modal="true" aria-labelledby="close-title" aria-describedby="close-text" data-testid="close-notice">
  <div class="head">
    <Mark size={32} />
    <h2 id="close-title" class="display d1">Galamay keeps running</h2>
  </div>
  <p id="close-text">
    Closing this window does not stop Galamay. It stays in the tray, at the bottom right of the screen, so your browser
    stays connected and requests from a chat can still reach you. Open it again from the tray icon. To stop it
    completely, choose Quit Galamay there.
  </p>
  <p class="muted sm">This note shows only once.</p>
  <div class="actions">
    <button type="button" class="btn btn-ink" data-testid="close-hide" bind:this={keep} disabled={app.busy.has('close')} onclick={() => void app.answerClose('hide')}>Close the window</button>
    <button type="button" class="btn btn-outline" disabled={app.busy.has('close')} onclick={() => void app.answerClose('quit')}>Quit Galamay</button>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: var(--gm-bg);
    opacity: 0.72;
  }

  .notice {
    position: fixed;
    top: var(--gm-space-8);
    left: 0;
    right: 0;
    margin: 0 auto;
    width: min(520px, calc(100% - 2 * var(--gm-space-6)));
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-6);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .actions {
    display: flex;
    gap: var(--gm-space-3);
    flex-wrap: wrap;
  }
</style>

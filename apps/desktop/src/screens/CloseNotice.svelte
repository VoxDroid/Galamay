<script lang="ts">
  // Asked when the user closes the window while the engine runs and Settings
  // says "Ask every time": keep Galamay running in the tray, or quit. The
  // answer is kept only if the user ticks the box. Cancel, or Escape, closes
  // the question, leaves the window open and keeps nothing.
  import type { AppState } from '../lib/state.svelte.ts';
  import Mark from '../lib/components/Mark.svelte';
  import { onWindows } from '../lib/text.ts';
  import { tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let remember = $state(false);
  const busy = $derived(app.busy.has('close'));

  // Where the focus was before the question took it; Cancel gives it back.
  const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  let keep = $state<HTMLButtonElement | null>(null);
  $effect(() => {
    keep?.focus();
  });

  function cancel(): void {
    if (busy) return;
    app.cancelClose();
    if (before?.isConnected) before.focus();
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    cancel();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim" role="presentation"></div>
<div class="notice raised reach" role="alertdialog" aria-modal="true" aria-labelledby="close-title" aria-describedby="close-text" data-testid="close-notice">
  <div class="head">
    <Mark size={32} />
    <h2 id="close-title" class="display d1">{tr('Keep Galamay running?')}</h2>
  </div>
  <p id="close-text">
    {onWindows()
      ? tr("Galamay can keep running in the tray, at the bottom right of the screen, so your browser stays connected and requests from a chat can still reach you. Open the window again from the tray icon, or by starting Galamay again. To stop it completely, choose Quit Galamay in the icon's menu.")
      : tr("Galamay can keep running in the tray, among the small icons at the edge of the screen, so your browser stays connected and requests from a chat can still reach you. Open the window again from the tray icon, or by starting Galamay again. To stop it completely, choose Quit Galamay in the icon's menu.")}
  </p>
  <label class="remember sm">
    <input type="checkbox" bind:checked={remember} disabled={busy} data-testid="close-remember" />
    <span>{tr('Remember my choice and stop asking. You can change it in Settings, under Window and startup.')}</span>
  </label>
  <div class="actions">
    <button type="button" class="btn btn-ink" data-testid="close-hide" bind:this={keep} disabled={busy} onclick={() => void app.answerClose('hide', remember)}
      >{tr('Keep running in the tray')}</button
    >
    <button type="button" class="btn btn-outline" data-testid="close-quit" disabled={busy} onclick={() => void app.answerClose('quit', remember)}
      >{tr('Quit Galamay')}</button
    >
    <button type="button" class="text-btn cancel" data-testid="close-cancel" disabled={busy} onclick={cancel}>{tr('Cancel')}</button>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: var(--gm-bg);
    opacity: 0.72;
    z-index: 6;
  }

  .notice {
    position: fixed;
    /* Clear of the title bar, over the arm and its tag. */
    top: calc(50px + var(--gm-space-7));
    z-index: 7;
    left: 0;
    right: 0;
    margin: 0 auto;
    width: min(560px, calc(100% - 2 * var(--gm-space-6)));
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-6);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .remember {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    flex-wrap: wrap;
  }

  .cancel {
    margin-left: auto;
  }
</style>

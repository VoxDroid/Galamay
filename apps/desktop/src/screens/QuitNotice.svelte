<script lang="ts">
  // Asked when the user quits while programs the AI started still run.
  // Quitting stops them, unless Settings says to leave background programs
  // running; then those started since keep running and Galamay can no
  // longer stop them. Cancel, or Escape, keeps Galamay running. The focus
  // starts on Cancel, so nothing that stops a process is the default.
  import type { AppState } from '../lib/state.svelte.ts';
  import Mark from '../lib/components/Mark.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const busy = $derived(app.busy.has('quit'));
  const running = $derived(app.runningProcesses);
  const left = $derived(running.filter((p) => p.detached).length);
  const stopped = $derived(running.length - left);
  let error = $state<string | null>(null);

  const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  let cancelButton = $state<HTMLButtonElement | null>(null);
  $effect(() => {
    cancelButton?.focus();
  });

  function cancel(): void {
    if (busy) return;
    app.cancelQuit();
    if (before?.isConnected) before.focus();
  }

  async function quit(): Promise<void> {
    error = null;
    const r = await app.confirmQuit();
    if (!r.ok) error = r.error.message;
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    cancel();
  }

</script>

<svelte:window {onkeydown} />

<div class="scrim" role="presentation"></div>
<div class="notice raised reach" role="alertdialog" aria-modal="true" aria-labelledby="quit-title" aria-describedby="quit-text" data-testid="quit-notice">
  <div class="head">
    <Mark size={32} />
    <h2 id="quit-title" class="display d1">{tr('Quit Galamay?')}</h2>
  </div>
  <div id="quit-text" class="text">
    <p data-testid="quit-running">
      {#if stopped > 0}{trn(stopped, 'Quitting stops {n} program the AI started.', 'Quitting stops {n} programs the AI started.')}{/if}
      {#if left > 0}{trn(left, '{n} program keeps running, and Galamay can no longer stop it.', '{n} programs keep running, and Galamay can no longer stop them.')}{/if}
    </p>
  </div>
  {#if error}<Alert kind="failed" text={say(error)} testid="quit-error" />{/if}
  <div class="actions">
    <button type="button" class="btn btn-ink" data-testid="quit-cancel" bind:this={cancelButton} disabled={busy} onclick={cancel}>{tr('Cancel')}</button>
    <button type="button" class="btn btn-outline" data-testid="quit-yes" disabled={busy} onclick={() => void quit()}>{tr('Quit')}</button>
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

  .actions {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    flex-wrap: wrap;
  }
</style>

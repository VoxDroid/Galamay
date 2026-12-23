<script lang="ts">
  // Asked before the approval mode is raised to Auto or Bypass, or to Accept
  // edits while changes wait for an answer, in the house
  // style of the close question: a raised panel over a scrim, Cancel and
  // Escape change nothing, and the focus starts on Cancel, so nothing that
  // raises the mode is the default.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ApprovalMode } from '../lib/types.ts';
  import { EVERY_MODE, modeInfo } from '../lib/modes.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, to, onclose }: { app: AppState; to: ApprovalMode; onclose: (raised: boolean) => void } = $props();

  const info = $derived(modeInfo(to));
  const busy = $derived(app.busy.has('mode'));
  const waiting = $derived(app.approvals.reduce((n, a) => n + a.calls.length, 0));
  let error = $state<string | null>(null);
  /** How many of the waiting calls the raise lets run, as the engine counts them now. */
  let willRun = $state<number | null>(null);
  $effect(() => {
    // Counted again when another change arrives or one is answered elsewhere.
    if (app.approvals.length === 0) return undefined;
    let current = true;
    willRun = null;
    void app.modeWouldRun(to).then((n) => {
      if (current) willRun = n;
    });
    return () => {
      current = false;
    };
  });

  let cancelButton = $state<HTMLButtonElement | null>(null);
  $effect(() => {
    cancelButton?.focus();
  });

  function cancel(): void {
    if (busy) return;
    onclose(false);
  }

  async function raise(): Promise<void> {
    error = null;
    const r = await app.setMode(to);
    if (r.ok) onclose(true);
    else error = r.error.message;
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    cancel();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim" role="presentation"></div>
<div
  class="notice raised reach"
  role="alertdialog"
  aria-modal="true"
  aria-labelledby="mode-title"
  aria-describedby="mode-text"
  data-testid="mode-confirm"
>
  <h2 id="mode-title" class="display d1">{tr('Switch to {label}?', { label: info.label })}</h2>
  <div id="mode-text" class="text">
    <p>{info.does}</p>
    <p class="muted">{EVERY_MODE}</p>
    {#if to === 'bypass'}
      <p class="strong">
        {tr('Galamay will no longer ask about anything, commands included, even after the AI has read file contents that could carry instructions meant for it. What a command does cannot be undone. Bypass lasts until Galamay quits; it then starts in Manual.')}
      </p>
    {/if}
    {#if waiting > 0}
      <p class="strong" data-testid="mode-confirm-waiting">
        {trn(waiting, '{n} change waits for your answer now.', '{n} changes wait for your answer now.')}
        {#if willRun === null}
          {tr('Those {label} lets go ahead will run at once, without asking.', { label: info.label })}
        {:else if willRun === 0}
          {tr('None of them will run without asking; they still wait for you.')}
        {:else if willRun === waiting}
          {waiting === 1 ? tr('It will run at once, without asking.') : tr('All of them will run at once, without asking.')}
        {:else}
          {trn(willRun, '{n} of them will run at once, without asking.', '{n} of them will run at once, without asking.')}
        {/if}
      </p>
    {/if}
  </div>
  {#if error}<Alert kind="failed" text={say(error)} testid="mode-confirm-error" />{/if}
  <div class="actions">
    <button type="button" class="btn btn-outline" data-testid="mode-confirm-yes" disabled={busy} onclick={() => void raise()}
      >{tr('Switch to {label}', { label: info.label })}</button
    >
    <button type="button" class="btn btn-ink cancel" data-testid="mode-confirm-cancel" bind:this={cancelButton} disabled={busy} onclick={cancel}
      >{tr('Cancel')}</button
    >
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

  .text {
    display: grid;
    gap: var(--gm-space-3);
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

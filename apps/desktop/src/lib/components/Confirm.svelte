<script lang="ts">
  // An inline confirmation that replaces the button that asked for it. The
  // safe choice comes first and takes the focus, so Enter never confirms by
  // accident. Escape, while the focus is in it, is the safe choice too.
  import type { Snippet } from 'svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    question,
    confirmLabel,
    cancelLabel = tr('Cancel'),
    changesFiles = false,
    risky = false,
    busy = false,
    onconfirm,
    oncancel,
    children,
    testid,
    otherLabel,
    onother,
  }: {
    question: string;
    confirmLabel: string;
    cancelLabel?: string;
    changesFiles?: boolean;
    /** The way ahead is not offered as the main one. */
    risky?: boolean;
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
    children?: Snippet | undefined;
    testid?: string | undefined;
    /** A second way to go ahead, shown after the first. */
    otherLabel?: string | undefined;
    onother?: (() => void) | undefined;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);
  $effect(() => {
    cancelButton?.focus();
  });

  let box = $state<HTMLDivElement | null>(null);
  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || busy || !(e.target instanceof Node) || !box?.contains(e.target)) return;
    e.preventDefault();
    oncancel();
  }
</script>

<svelte:window {onkeydown} />

<div bind:this={box} class="confirm raised reach" role="group" aria-label={question} data-testid={testid}>
  <p class="lg">{question}</p>
  {#if children}<div class="detail muted">{@render children()}</div>{/if}
  <div class="actions">
    <button type="button" class="btn btn-outline" bind:this={cancelButton} disabled={busy} onclick={oncancel}
      >{cancelLabel}</button
    >
    <button
      type="button"
      class="btn {risky ? 'btn-outline' : changesFiles ? 'btn-accent' : 'btn-ink'}"
      disabled={busy}
      data-testid={testid ? `${testid}-yes` : undefined}
      onclick={onconfirm}>{confirmLabel}</button
    >
    {#if otherLabel && onother}
      <button type="button" class="btn btn-outline" disabled={busy} data-testid={testid ? `${testid}-other` : undefined} onclick={onother}
        >{otherLabel}</button
      >
    {/if}
  </div>
</div>

<style>
  .confirm {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-5);
    max-width: 560px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
    margin-top: var(--gm-space-2);
  }
</style>

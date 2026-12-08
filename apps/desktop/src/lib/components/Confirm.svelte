<script lang="ts">
  // An inline confirmation that replaces the button that asked for it. The
  // safe choice comes first and takes the focus, so Enter never confirms by
  // accident.
  import type { Snippet } from 'svelte';

  let {
    question,
    confirmLabel,
    cancelLabel = 'Cancel',
    changesFiles = false,
    busy = false,
    onconfirm,
    oncancel,
    children,
    testid,
  }: {
    question: string;
    confirmLabel: string;
    cancelLabel?: string;
    changesFiles?: boolean;
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
    children?: Snippet | undefined;
    testid?: string | undefined;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);
  $effect(() => {
    cancelButton?.focus();
  });
</script>

<div class="confirm raised reach" role="group" aria-label={question} data-testid={testid}>
  <p class="lg">{question}</p>
  {#if children}<div class="detail muted">{@render children()}</div>{/if}
  <div class="actions">
    <button type="button" class="btn btn-outline" bind:this={cancelButton} disabled={busy} onclick={oncancel}
      >{cancelLabel}</button
    >
    <button
      type="button"
      class="btn {changesFiles ? 'btn-accent' : 'btn-ink'}"
      disabled={busy}
      data-testid={testid ? `${testid}-yes` : undefined}
      onclick={onconfirm}>{confirmLabel}</button
    >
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

<script lang="ts">
  // A closed group on a settings page. Its line says what in it is not as it
  // was shipped, so nothing changed is hidden.
  import type { Snippet } from 'svelte';

  let { title, notes = [], testid, children }: { title: string; notes?: readonly (string | boolean | null | undefined)[]; testid: string; children: Snippet } = $props();

  const changed = $derived(notes.filter((n) => typeof n === 'string').join(', '));
</script>

<details class="fold" data-testid={testid}>
  <summary>
    <span class="strong">{title}</span>
    {#if changed}<span class="muted sm" data-testid={`${testid}-changed`}>{changed}</span>{/if}
  </summary>
  <div class="inside">{@render children()}</div>
</details>

<style>
  .fold {
    max-width: 760px;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  summary {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-4);
    min-height: var(--gm-hit-min);
    padding: var(--gm-space-3) 0;
    cursor: pointer;
  }

  summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  summary::before {
    content: '+';
    width: 1ch;
    font-family: var(--gm-font-mono);
  }

  .fold[open] > summary::before {
    content: '-';
  }

  .inside {
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-2) 0 var(--gm-space-5);
    min-width: 0;
  }
</style>

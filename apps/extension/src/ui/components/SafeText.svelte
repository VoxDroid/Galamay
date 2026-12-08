<script lang="ts">
  // Prose that came from the AI, the engine or the disk: a summary, a reason,
  // an error. Always text nodes, never HTML; hidden and direction-changing
  // characters are shown as marked escapes, long words wrap, and very long
  // text is cut with "Show all" (the rest stays in the document, out of view).
  import Pieces from './Pieces.svelte';
  import { charCount, cutEnd, oneLine as flatten, proseParts } from '../lib/visible.ts';
  import { plural } from '../lib/text.ts';

  let {
    value,
    max = 600,
    oneLine = false,
    testid,
    class: cls = '',
  }: { value: string; max?: number; oneLine?: boolean; testid?: string | undefined; class?: string } = $props();

  let whole = $state(false);
  const parts = $derived(proseParts(oneLine ? flatten(value) : value));
  const cut = $derived(cutEnd(parts, max));
</script>

<span class="safe untrusted {cls}" class:multi={!oneLine} data-testid={testid}
  ><Pieces pieces={cut.shown} />{#if cut.cut}<span class="gap" class:folded={!whole} aria-hidden="true"></span><span
      class="rest"
      class:folded={!whole}><Pieces pieces={cut.rest} /></span
    >{/if}</span
>{#if cut.cut}
  <button type="button" class="text-btn sm more" onclick={() => (whole = !whole)}>
    {whole ? 'Show less' : `Show all ${plural(charCount(value), 'character', 'characters')}`}
  </button>
{/if}

<style>
  .multi {
    white-space: pre-line;
  }

  .rest.folded {
    display: none;
  }

  .gap {
    display: none;
  }

  .gap.folded {
    display: inline;
  }

  .gap.folded::before {
    content: '\2026';
  }

  .more {
    min-height: 0;
    margin-left: var(--gm-space-2);
  }
</style>

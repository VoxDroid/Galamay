<script lang="ts">
  // A path or file name from the engine, shown the one way paths are shown:
  // in Mono, with this system's separators, hidden and direction-changing
  // characters as marked escapes, and cut in the middle when long so both the
  // start and the file name stay in view. The whole path stays in the
  // document; "Show all" puts the middle back on screen, wrapped.
  import Pieces from './Pieces.svelte';
  import { charCount, displayPath } from '../lib/visible.ts';
  import { plural } from '../lib/text.ts';

  // About two lines of Mono in a side panel.
  let { value, max = 80, testid }: { value: string; max?: number; testid?: string | undefined } = $props();

  let whole = $state(false);
  const shown = $derived(displayPath(value, max));
  const folded = $derived(shown.cut && !whole);
</script>

<span class="path">
  <span class="mono untrusted-path" class:whole={whole && shown.cut} data-testid={testid} data-cut={folded ? 'true' : undefined}
    ><Pieces pieces={shown.head} />{#if shown.cut}<span class="gap" class:folded aria-hidden="true"></span><span
        class="middle"
        class:folded><Pieces pieces={shown.middle} /></span
      ><Pieces pieces={shown.tail} />{/if}</span
  >
  {#if shown.cut}
    <button type="button" class="text-btn sm toggle" onclick={() => (whole = !whole)}>
      {whole ? 'Show less' : `Show all ${plural(charCount(value), 'character', 'characters')}`}
    </button>
  {/if}
</span>

<style>
  .path {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
    min-width: 0;
    max-width: 100%;
  }

  .whole {
    display: block;
    max-height: 12em;
    overflow-y: auto;
    width: 100%;
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
    padding: var(--gm-space-2) var(--gm-space-3);
  }

  /* The cut middle stays in the document, out of view; an ellipsis that is
     not part of the text stands in for it. */
  .middle.folded {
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

  .toggle {
    font-size: var(--gm-size-sm);
    min-height: 0;
  }
</style>

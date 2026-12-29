<script lang="ts">
  // A path or file name from the engine, shown the one way paths are shown:
  // in Mono, with this system's separators, hidden and direction-changing
  // characters as marked escapes, whole and wrapped up to PATH_SHOWN_WHOLE
  // characters, and only past that cut in the middle so both the start and
  // the file name stay in view. The whole path stays in the document; "Show
  // all" puts the middle back on screen, wrapped. One rule for every path,
  // with no length chosen where it is used. With `copy` (the button's name
  // for screen readers), a Copy button copies the whole path as shown whole.
  import CopyButton from './CopyButton.svelte';
  import Pieces from './Pieces.svelte';
  import { PATH_SHOWN_WHOLE, charCount, displayPath, displayPathText, segments, type Piece } from '../lib/visible.ts';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { value, testid, copy }: { value: string; testid?: string | undefined; copy?: string | undefined } = $props();

  let whole = $state(false);
  const shown = $derived(displayPath(value, PATH_SHOWN_WHOLE));
  const folded = $derived(shown.cut && !whole);
</script>

{#snippet parts(pieces: Piece[])}{#each segments(pieces) as group, i (i)}<span class="seg"><Pieces pieces={group} /></span>{/each}{/snippet}

<span class="path">
  <span class="mono untrusted-path" class:whole={whole && shown.cut} data-testid={testid} data-cut={folded ? 'true' : undefined}
    >{@render parts(shown.head)}{#if shown.cut}<span class="gap" class:folded aria-hidden="true"></span><span
        class="middle"
        class:folded>{@render parts(shown.middle)}</span
      >{@render parts(shown.tail)}{/if}</span
  >
  {#if shown.cut}
    <button type="button" class="text-btn sm toggle" onclick={() => (whole = !whole)}>
      {whole ? tr('Show less') : trn(charCount(value), 'Show all {n} character', 'Show all {n} characters')}
    </button>
  {/if}
  {#if copy}<CopyButton text={displayPathText(value)} what={copy} testid={testid ? `${testid}-copy` : undefined} />{/if}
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

  /* One box per folder name: a line breaks after a separator, not at a hyphen in a name. */
  .seg {
    display: inline-block;
    max-width: 100%;
    vertical-align: top;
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

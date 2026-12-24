<script lang="ts">
  // Prose that came from an AI, a chat or the engine: a goal, a summary, a
  // reason, an error. Always text nodes, never HTML; hidden and
  // direction-changing characters are shown as marked escapes, long words
  // wrap, and very long text is cut with "Show all".
  import Pieces from './Pieces.svelte';
  import { charCount, cutEnd, proseParts } from '../text.ts';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let {
    value,
    max = 600,
    oneLine = false,
    class: cls = '',
  }: { value: string; max?: number; oneLine?: boolean; class?: string } = $props();

  let whole = $state(false);
  const parts = $derived(proseParts(value, oneLine));
  // One place is kept for the ellipsis.
  const cut = $derived(cutEnd(parts, max - 1));
  const long = $derived(cutEnd(parts, max).cut);
</script>

<span class={`safe untrusted ${cls}`} class:multi={!oneLine}
  >{#if whole || !long}<Pieces pieces={parts} />{:else}<Pieces pieces={cut.shown} />{'\u{2026}'}{/if}</span
>{#if long}
  <button type="button" class="text-btn sm more" onclick={() => (whole = !whole)}>
    {whole ? tr('Show less') : trn(charCount(value), 'Show all {n} character', 'Show all {n} characters')}
  </button>
{/if}

<style>
  .multi {
    white-space: pre-line;
  }

  .more {
    min-height: 24px;
    margin-left: var(--gm-space-2);
  }
</style>

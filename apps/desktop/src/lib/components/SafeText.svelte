<script lang="ts">
  // Prose that came from an AI or a chat: a goal, a summary, a reason. Always
  // a text node, never HTML; hidden and direction-changing characters are made
  // visible, long words wrap, and very long text is cut with "Show all".
  import { charCount, endTruncate, oneLine as flatten, plural, visibleProse } from '../text.ts';

  let {
    value,
    max = 600,
    oneLine = false,
    class: cls = '',
  }: { value: string; max?: number; oneLine?: boolean; class?: string } = $props();

  let whole = $state(false);
  const shown = $derived(oneLine ? flatten(visibleProse(value)) : visibleProse(value));
  const cut = $derived(endTruncate(shown, max));
</script>

<span class="safe untrusted {cls}" class:multi={!oneLine}>{whole ? shown : cut.text}</span>{#if cut.cut}
  <button type="button" class="text-btn sm more" onclick={() => (whole = !whole)}>
    {whole ? 'Show less' : `Show all ${plural(charCount(value), 'character', 'characters')}`}
  </button>
{/if}

<style>
  .multi {
    white-space: pre-line;
  }

  .more {
    min-height: 0;
    margin-left: var(--gm-space-2);
  }
</style>

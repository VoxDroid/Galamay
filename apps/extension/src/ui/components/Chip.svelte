<script lang="ts">
  // A status chip: always the glyph and the word, never colour alone.
  import Glyph from './Glyph.svelte';
  import type { StatusLook } from '../lib/text.ts';

  let { look, testid }: { look: StatusLook; testid?: string | undefined } = $props();
</script>

<span class="chip" data-palette={look.palette} data-testid={testid}><Glyph name={look.glyph} size={16} /><span
    >{look.word}</span
  ></span>

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    height: var(--gm-chip-height);
    padding: 0 var(--gm-space-3) 0 var(--gm-space-2);
    border-radius: var(--gm-radius-sm);
    background: var(--st-bg);
    color: var(--st-fg);
    font-size: var(--gm-size-xs);
    line-height: var(--gm-leading-xs);
    font-weight: var(--gm-weight-strong);
    white-space: nowrap;
    flex: none;
    transition:
      background-color var(--gm-dur-tap) var(--gm-ease-reach),
      color var(--gm-dur-tap) var(--gm-ease-reach);
  }
</style>

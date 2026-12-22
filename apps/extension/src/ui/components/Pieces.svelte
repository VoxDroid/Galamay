<script lang="ts">
  // Displayed text: plain runs as text nodes, and the escape of each hidden
  // character set apart in the accent colour. Never HTML.
  import type { Piece } from '../lib/visible.ts';
  import { tr } from '../../generated/i18n/tr.ts';

  let { pieces }: { pieces: readonly Piece[] } = $props();
</script>

{#each pieces as p, i (i)}{#if p.escape}<span class="esc" title={tr('A hidden character, shown as its code')}>{p.text}</span
    >{:else}{p.text}{/if}{/each}

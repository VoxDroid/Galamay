<script lang="ts">
  // Exact text, in Mono and read-only: the raw exchange with the chat, or a
  // block of output. Nothing is dropped; line breaks and tabs stay, every
  // other hidden or direction-changing character is shown as a marked escape,
  // and markup is only ever text.
  import Pieces from './Pieces.svelte';
  import { rawParts } from '../lib/visible.ts';

  let { value, testid, label }: { value: string; testid?: string | undefined; label?: string | undefined } = $props();
</script>

<pre class="mono raw-text" data-testid={testid} aria-label={label}><Pieces pieces={rawParts(value)} /></pre>

<style>
  .raw-text {
    margin: 0;
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 18em;
    overflow: auto;
    unicode-bidi: isolate;
    direction: ltr;
    min-width: 0;
  }
</style>

<script lang="ts">
  // A sentence with something drawn in it: `text` is the English sentence,
  // `{path}` and `<b>words</b>` in it are places, and each is drawn by the
  // snippet of that name. A translation may move them. With `n`, `text` is
  // the plural and `one` the singular.
  import type { Snippet } from 'svelte';
  import { trParts, type Vars } from './tr.ts';

  interface Props {
    text: string;
    vars?: Vars;
    n?: number;
    one?: string;
    [slot: string]: Snippet<[string]> | Vars | string | number | undefined;
  }

  let { text, vars, n, one, ...slots }: Props = $props();
  const parts = $derived(trParts(text, Object.keys(slots), vars, n === undefined ? undefined : { count: n, one: one ?? text }));
</script>

{#each parts as p, i (i)}{#if p.slot === null}{p.text}{:else}{@render (slots[p.slot] as Snippet<[string]>)(p.text)}{/if}{/each}

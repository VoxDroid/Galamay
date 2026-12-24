<script lang="ts">
  // The arguments of a call, in full. A text of several lines among them (a
  // script, a letter) is shown as those lines, each in a box of its own that
  // nothing written in it can leave; otherwise the JSON itself.
  import Pieces from './Pieces.svelte';
  import RawText from './RawText.svelte';
  import { rawParts, shownArguments } from '../lib/visible.ts';

  let { value, testid }: { value: string; testid: string } = $props();

  const named = $derived(shownArguments(value));
</script>

{#if named}
  <div class="named" data-testid={testid}>
    {#each named as a (a.name)}
      <div data-testid="argument">
        <p class="mono sm strong"><Pieces pieces={rawParts(a.name)} /></p>
        <RawText value={a.value} />
      </div>
    {/each}
  </div>
{:else}
  <RawText {value} {testid} />
{/if}

<style>
  .named {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .named p {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>

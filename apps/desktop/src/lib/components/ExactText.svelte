<script lang="ts">
  // Text the user decides on, exactly as it is: every space, tab and line
  // break stays, hidden characters are marked escapes, and markup is only
  // ever text. With `args`, the text is the JSON of a call's arguments, and a
  // text of several lines among them is shown as those lines, in a box of
  // its own that nothing written in it can leave.
  import Pieces from './Pieces.svelte';
  import { exactParts, shownArguments } from '../text.ts';

  let { value, args = false }: { value: string; args?: boolean } = $props();

  const named = $derived(args ? shownArguments(value) : null);
</script>

{#if named}
  {#each named as a (a.name)}
    <span class="arg" data-testid="argument"
      ><span class="name"><Pieces pieces={exactParts(a.name)} /></span><span class="exact untrusted" class:lines={a.lines}
        ><Pieces pieces={exactParts(a.value)} /></span
      ></span
    >
  {/each}
{:else}
  <span class="exact untrusted"><Pieces pieces={exactParts(value)} /></span>
{/if}

<style>
  .exact {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    unicode-bidi: isolate;
    direction: ltr;
  }

  .arg,
  .name,
  .lines {
    display: block;
  }

  .arg + :global(.arg) {
    margin-top: var(--gm-space-3);
  }

  .name {
    font-weight: var(--gm-weight-strong);
  }

  .lines {
    margin-top: var(--gm-space-1);
    padding-left: var(--gm-space-3);
    border-left: 2px solid var(--gm-line);
  }
</style>

<script lang="ts">
  // A path or file name from the engine, shown the one way paths are shown:
  // in Mono, with this system's separators, hidden and direction-changing
  // characters as marked escapes, and cut in the middle when long so both
  // the start and the file name stay in view. Nothing is hidden for good:
  // "Show all" reveals the whole path, wrapped. A path the engine already
  // shortened says so, with its full length. A path that did not come from
  // the engine (`raw`: the data folder, a folder the user typed) is first
  // put in the form the engine shows paths, so it is escaped the same way.
  import { charCount, displayPath, plural, shownPath, splitShortened } from '../text.ts';

  let { value, max = 64, raw = false }: { value: string; max?: number; raw?: boolean } = $props();

  let whole = $state(false);
  const split = $derived(raw ? { path: shownPath(value), fullLength: null } : splitShortened(value));
  const full = $derived(displayPath(split.path));
  const cut = $derived(displayPath(split.path, max));
  const shown = $derived(whole || !cut.cut ? full.pieces : cut.pieces);
</script>

<span class="path">
  <span
    class="mono untrusted-path"
    class:whole={whole && cut.cut}
    data-testid="path"
    data-cut={cut.cut && !whole ? 'true' : undefined}
    >{#each shown as p, i (i)}{#if p.escape}<span class="esc" title="A hidden character, shown as its code">{p.text}</span>{:else}{p.text}{/if}{/each}</span
  >
  {#if split.fullLength !== null}
    <span class="muted sm" data-testid="path-shortened">Shortened by Galamay; the full path has {split.fullLength} characters.</span>
  {/if}
  {#if cut.cut}
    <button type="button" class="text-btn sm toggle" onclick={() => (whole = !whole)}>
      {whole ? 'Show less' : `Show all ${plural(charCount(split.path), 'character', 'characters')}`}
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

  .esc {
    color: var(--gm-accent);
    background: var(--gm-accent-tint);
    border-radius: 2px;
    padding: 0 1px;
  }

  .toggle {
    font-size: var(--gm-size-sm);
    min-height: 0;
  }
</style>

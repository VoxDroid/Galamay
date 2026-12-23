<script lang="ts">
  // A path or file name from the engine, shown the one way paths are shown:
  // in Mono, with this system's separators, hidden and direction-changing
  // characters as marked escapes, and cut in the middle when long so both
  // the start and the file name stay in view. Nothing is hidden for good:
  // "Show all" reveals the whole path, wrapped. A path the engine already
  // shortened says so, with its full length. A path that did not come from
  // the engine (`raw`: the data folder, a folder the user typed) is first
  // put in the form the engine shows paths, so it is escaped the same way.
  // With `copy`, a Copy button copies the whole path as shown whole.
  import Pieces from './Pieces.svelte';
  import CopyButton from './CopyButton.svelte';
  import { PATH_SHOWN_WHOLE, charCount, displayPath, piecesText, shownPath, splitShortened } from '../text.ts';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let {
    value,
    max = PATH_SHOWN_WHOLE,
    raw = false,
    copy,
    copyTestid,
  }: {
    value: string;
    max?: number;
    raw?: boolean;
    /** The Copy button's name for screen readers; no button without it. */
    copy?: string | undefined;
    copyTestid?: string | undefined;
  } = $props();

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
    ><Pieces pieces={shown} /></span
  >
  {#if split.fullLength !== null}
    <span class="muted sm" data-testid="path-shortened">{tr('Shortened by Galamay; the full path has {fullLength} characters.', { fullLength: split.fullLength })}</span>
  {/if}
  {#if cut.cut}
    <button type="button" class="text-btn sm toggle" onclick={() => (whole = !whole)}>
      {whole ? tr('Show less') : trn(charCount(split.path), 'Show all {n} character', 'Show all {n} characters')}
    </button>
  {/if}
  {#if copy}<CopyButton text={piecesText(full.pieces)} what={copy} testid={copyTestid} />{/if}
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

  .toggle {
    font-size: var(--gm-size-sm);
    min-height: 24px;
  }
</style>

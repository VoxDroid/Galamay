<script lang="ts">
  // What is inside a folder that a call deletes or moves, as the app counted
  // it when it made the preview: the counts, the total size, the first
  // entries by name (paths relative to the folder, shown like every other
  // path), how many more there are, and a plain line when the count stopped
  // early so the numbers are only a lower bound. Nothing is left out without
  // saying so.
  import type { FolderContents } from '../../shared/protocol.ts';
  import { bytesText } from '../lib/text.ts';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { contents }: { contents: FolderContents } = $props();

  /** Whole sentences; "at least" where the count stopped early. */
  const counts = $derived.by(() => {
    const { files, folders, complete } = contents;
    const size = bytesText(contents.bytes);
    if (folders === 1) {
      return complete
        ? trn(files, '{n} file and 1 folder, {size} in all.', '{n} files and 1 folder, {size} in all.', { size })
        : trn(files, 'at least {n} file and 1 folder, {size} in all.', 'at least {n} files and 1 folder, {size} in all.', { size });
    }
    return complete
      ? trn(files, '{n} file and {folders} folders, {size} in all.', '{n} files and {folders} folders, {size} in all.', { folders, size })
      : trn(files, 'at least {n} file and {folders} folders, {size} in all.', 'at least {n} files and {folders} folders, {size} in all.', { folders, size });
  });
</script>

<div class="contents" data-testid="approval-contents" data-complete={contents.complete ? 'true' : 'false'}>
  <p class="sm"><span class="strong">{tr('Inside this folder:')}</span> <span data-testid="contents-counts">{counts}</span></p>
  {#if !contents.complete}
    <p class="sm partial" data-testid="contents-incomplete">
      <Glyph name="blocked" size={16} /><span
        >{tr('The count stopped early, at the limit of 100,000 entries or where part of the folder could not be read. There may be more than this.')}</span
      >
    </p>
  {/if}
  {#if contents.sample.length > 0}
    <ul class="plain sample" data-testid="contents-sample">
      {#each contents.sample as entry, i (i)}
        <li><PathText value={entry} testid="contents-entry" /></li>
      {/each}
    </ul>
  {/if}
  {#if contents.more > 0}
    <p class="sm muted" data-testid="contents-more">
      {contents.sample.length > 0
        ? trn(contents.more, 'and {n} more entry not listed here.', 'and {n} more entries not listed here.')
        : trn(contents.more, 'and {n} more entry.', 'and {n} more entries.')}
    </p>
  {/if}
</div>

<style>
  .contents {
    display: grid;
    gap: var(--gm-space-2);
    margin-top: var(--gm-space-2);
    padding-left: var(--gm-space-3);
    border-left: var(--gm-border-hair) solid var(--gm-line-strong);
    min-width: 0;
  }

  .partial {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-2);
  }

  .partial > :global(svg) {
    flex: none;
    margin-top: 1px;
  }

  .sample {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }
</style>

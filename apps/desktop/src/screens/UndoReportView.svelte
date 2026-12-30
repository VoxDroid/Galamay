<script lang="ts">
  // The report of an undo: how many changes were restored, and each one that
  // was not, with the path and the reason.
  import type { UndoFailure, UndoReport } from '../lib/types.ts';
  import Chip from '../lib/components/Chip.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { nativePathsIn } from '../lib/text.ts';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { report }: { report: UndoReport } = $props();

  const failed = $derived(report.failed.filter((f) => f.kept !== true));
  const kept = $derived(report.failed.filter((f) => f.kept === true));
  const clean = $derived(failed.length === 0);
</script>

<div class="report reach" data-testid="undo-report" role="status">
  <div class="head">
    <Chip
      look={clean
        ? { palette: 'done', glyph: 'undone', word: tr('undone') }
        : { palette: 'failed', glyph: 'failed', word: tr('partly undone') }}
    />
    <p class="strong" data-testid="undo-restored">
      {#if report.restored === 0 && clean}
        {tr('There was nothing left to undo.')}
      {:else}
        {trn(report.restored, 'Restored {n} change.', 'Restored {n} changes.')}
      {/if}
    </p>
  </div>
  {#if !clean}
    <p class="sm">
      {trn(
        failed.length,
        '{n} change was not undone. Galamay never overwrites or deletes something that changed after it made its change, so these were left as they are:',
        '{n} changes were not undone. Galamay never overwrites or deletes something that changed after it made its change, so these were left as they are:',
      )}
    </p>
    {@render steps(failed, 'undo-failed')}
  {/if}
  {#if kept.length > 0}
    <p class="sm">{tr('What commands and other programs did stays:')}</p>
    {@render steps(kept, 'undo-kept')}
  {/if}
</div>

{#snippet steps(list: UndoFailure[], testid: string)}
  <ul class="failed" data-testid={testid}>
    {#each list as f, i (i)}
      <li>
        <span class="faint xs">{tr('step {step}', { step: String(f.step) })}</span>
        <PathText value={f.path} />
        <span class="sm"><SafeText value={nativePathsIn(say(f.reason), [f.path])} max={400} /></span>
      </li>
    {/each}
  </ul>
{/snippet}

<style>
  .report {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-md);
    min-width: 0;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .failed {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  .failed li {
    display: grid;
    gap: var(--gm-space-1);
    padding: var(--gm-space-3);
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
    min-width: 0;
  }
</style>

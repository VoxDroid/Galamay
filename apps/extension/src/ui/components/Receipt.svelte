<script lang="ts">
  // What an ended task did, before its steps: the files and folders it changed
  // (the folder they share named once), how many commands ran, how long it
  // took, and Undo. All of it is in the steps too. A command or a tool of a
  // server may change files no step names, so "No files changed." is said only
  // where that is sure; and a long task counts only the steps still kept.
  import type { Card } from '../../shared/protocol.ts';
  import { canUndo, type TaskView } from '../../shared/internal.ts';
  import { changedFiles, changedNothing, commandsRun } from '../lib/receipt.ts';
  import { commonFolder } from '../lib/visible.ts';
  import { durationText } from '../lib/text.ts';
  import PathText from './PathText.svelte';
  import UndoTask from './UndoTask.svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { task, connected, undo, elapsed }: { task: TaskView; connected: boolean; undo: () => void; elapsed: number | null } = $props();

  const FILES_SHOWN = 5;

  const changed = $derived(changedFiles(task.cards));
  const common = $derived(commonFolder(changed.files));
  const names = $derived(common?.names ?? changed.files);
  const total = $derived(changed.files.length + changed.unnamed);
  const earlier = $derived(task.earlier ?? 0);
  const nothing = $derived(total === 0 && changedNothing(task.cards, earlier));
  const commands = $derived(commandsRun(task.cards));
  const failed = $derived(task.cards.filter((c: Card) => c.status === 'failed' || c.status === 'blocked' || c.status === 'denied').length);
</script>

{#snippet list(of: readonly string[])}
  <ul class="plain files sm">
    {#each of as name (name)}
      <li data-testid="receipt-file"><PathText value={name} /></li>
    {/each}
  </ul>
{/snippet}

<div class="receipt" data-testid="receipt">
  <p class="counts sm">
    {#if total > 0 || nothing}
      <span class="strong" data-testid="receipt-changed">{nothing ? tr('No files changed.') : trn(total, '{n} file or folder changed', '{n} files or folders changed')}</span>
    {/if}
    {#if commands > 0}<span data-testid="receipt-commands">{trn(commands, '{n} command run', '{n} commands run')}</span>{/if}
    {#if failed > 0}<span data-testid="receipt-failed">{trn(failed, '{n} step did not run or failed', '{n} steps did not run or failed')}</span>{/if}
    {#if elapsed !== null}<span class="muted" data-testid="receipt-time">{durationText(elapsed)}</span>{/if}
  </p>
  {#if earlier > 0}
    <p class="sm muted" data-testid="receipt-partial">{tr("Counted from the steps kept here. The app's History has all of them.")}</p>
  {/if}
  {#if common !== null}
    <p class="sm muted" data-testid="receipt-folder">{`${tr('In')} `}<PathText value={common.folder} /></p>
  {/if}
  {#if names.length > 0}
    {@render list(names.slice(0, FILES_SHOWN))}
    {#if names.length > FILES_SHOWN}
      <details class="sm" data-testid="receipt-more">
        <summary class="muted">{trn(names.length - FILES_SHOWN, '{n} more', '{n} more')}</summary>
        {@render list(names.slice(FILES_SHOWN))}
      </details>
    {/if}
  {/if}
  {#if canUndo(task)}
    <!-- An open question belongs to the task it was asked about: another task starts without one. -->
    <div class="undo">{#key task.task}<UndoTask {task} {connected} {undo} />{/key}</div>
  {/if}
</div>

<style>
  .receipt {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .counts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-1) var(--gm-space-4);
  }

  .files {
    display: grid;
    gap: var(--gm-space-1);
    padding-left: var(--gm-space-3);
    border-left: var(--gm-border-hair) solid var(--gm-line);
    min-width: 0;
  }

  summary {
    cursor: pointer;
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .undo {
    display: grid;
    justify-items: start;
  }
</style>

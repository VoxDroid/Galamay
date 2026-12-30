<script lang="ts">
  // "Undo this task", with the desktop app's confirmation: an undo cannot
  // itself be undone, so the button asks first, inline, with Cancel taking
  // the focus. Used for the task shown and for the earlier tasks of the tab.
  import { undoableChanges, type TaskView } from '../../shared/internal.ts';
  import Confirm from './Confirm.svelte';
  import Glyph from './Glyph.svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { task, connected, undo, testid = 'undo' }: { task: TaskView; connected: boolean; undo: () => void; testid?: string } = $props();

  const n = $derived(undoableChanges(task));
  let asking = $state(false);
  let button = $state<HTMLButtonElement | null>(null);
</script>

{#if asking}
  <Confirm
    question={n === 1 ? tr('Undo the change this task made?') : trn(n, 'Undo all {n} changes this task made?', 'Undo all {n} changes this task made?', { n: String(n) })}
    confirmLabel={n === 1 ? tr('Undo the change') : trn(n, 'Undo {n} changes', 'Undo {n} changes', { n: String(n) })}
    cancelLabel={tr('Keep the changes')}
    changesFiles
    busy={task.undo?.pending === true}
    testid={`${testid}-confirm`}
    onconfirm={() => {
      asking = false;
      undo();
    }}
    oncancel={() => {
      asking = false;
      queueMicrotask(() => button?.focus());
    }}
  >
    {tr('Galamay puts back the files it changed itself, newest change first. A file that was changed again since is left alone and listed in the report. What commands and other programs did stays. An undo cannot itself be undone.')}
  </Confirm>
{:else}
  <button
    type="button"
    class="btn btn-accent"
    bind:this={button}
    data-testid={testid}
    disabled={!connected || task.undo?.pending === true}
    onclick={() => (asking = true)}><Glyph name="undo" size={16} />{` ${tr('Undo this task')}`}</button
  >
{/if}

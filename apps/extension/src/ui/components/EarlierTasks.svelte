<script lang="ts">
  // The tab's earlier tasks, newest first, collapsed under "Earlier in this
  // tab": when a new task starts, the last one's Undo is still here. Each
  // says how it ended and how many changes it made, and offers Undo (with
  // its confirmation) while it can be undone from the panel.
  import { canUndo, undoableChanges, type TaskView } from '../../shared/internal.ts';
  import { GONE_LOOK, GONE_TEXT, taskLook, taskStateText } from '../lib/text.ts';
  import Glyph from './Glyph.svelte';
  import UndoTask from './UndoTask.svelte';
  import { language, tr, trn } from '../../generated/i18n/tr.ts';

  let { tasks, connected, undo }: { tasks: readonly TaskView[]; connected: boolean; undo: (task: string) => void } = $props();

  // English keeps the browser's own way of writing the time.
  const time = (at: number): string => new Date(at).toLocaleTimeString(language() === 'en' ? [] : language(), { hour: '2-digit', minute: '2-digit' });
</script>

{#if tasks.length > 0}
  <details class="earlier" data-testid="earlier-tasks">
    <summary class="sm strong">{tr('Earlier in this tab ({length})', { length: tasks.length })}</summary>
    <ul class="plain list">
      {#each tasks as t (t.task)}
        {@const gone = t.gone === true}
        {@const look = gone ? GONE_LOOK : taskLook(t.state)}
        {@const n = undoableChanges(t)}
        <li class="item" data-testid="earlier-task" data-task-id={t.task}>
          <p class="sm line">
            <span class="state" data-palette={look.palette}><Glyph name={look.glyph} size={16} /></span>
            <span class="strong">{gone ? GONE_TEXT : taskStateText(t.state)}</span>
            <span class="muted">{time(t.updatedAt)}</span>
            {#if n > 0}<span class="muted">{trn(n, '{n} change that can be undone', '{n} changes that can be undone')}</span>{/if}
          </p>
          {#if t.undo?.pending}
            <p class="sm muted" role="status">{tr('Undoing the changes of this task.')}</p>
          {:else if t.undo}
            <p class="sm muted" data-testid="earlier-undone">{trn(t.undo.restored ?? 0, 'Restored {n} change.', 'Restored {n} changes.')}</p>
          {/if}
          {#if canUndo(t)}
            <UndoTask task={t} {connected} undo={() => undo(t.task)} testid="earlier-undo" />
          {/if}
        </li>
      {/each}
    </ul>
  </details>
{/if}

<style>
  .earlier {
    display: grid;
    gap: var(--gm-space-3);
  }

  summary {
    cursor: pointer;
  }

  .list {
    display: grid;
    gap: var(--gm-space-3);
    margin-top: var(--gm-space-3);
  }

  .item {
    display: grid;
    gap: var(--gm-space-2);
    justify-items: start;
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-2) var(--gm-space-3);
  }

  .state {
    display: inline-flex;
    color: var(--st-mark);
  }
</style>

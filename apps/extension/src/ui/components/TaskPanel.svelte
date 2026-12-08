<script lang="ts">
  import type { Remember } from '../../shared/protocol.ts';
  import type { TaskView } from '../../shared/internal.ts';
  import { taskStateText } from '../lib/text.ts';
  import ApprovalView from './ApprovalView.svelte';
  import CardItem from './CardItem.svelte';

  let {
    task,
    connected,
    decide,
    stop,
    undo,
  }: {
    task: TaskView;
    connected: boolean;
    decide: (callIds: string[], allow: boolean, remember: Remember) => void;
    stop: () => void;
    undo: () => void;
  } = $props();

  const active = $derived(task.state === null || task.state === 'running' || task.state === 'waiting_approval' || task.state === 'paused');
  const undoable = $derived(!active && task.cards.some((c) => c.reversible && c.status === 'done'));
</script>

<section class="task" data-testid="task" data-task-id={task.task} data-state={task.state ?? ''}>
  <div class="row head">
    <h2 data-testid="task-state">{taskStateText(task.state)}</h2>
    {#if active}
      <button class="danger" data-testid="stop" onclick={stop}>Stop</button>
    {/if}
    {#if undoable}
      <button data-testid="undo" disabled={!connected || task.undo?.pending === true} onclick={undo}>Undo task</button>
    {/if}
  </div>
  {#if task.reason}<p class="muted" data-testid="task-reason">{task.reason}</p>{/if}
  {#if task.error}<p class="danger-text" role="alert" data-testid="task-error">{task.error}</p>{/if}

  {#if task.undo}
    <div class="box" data-testid="undo-report">
      {#if task.undo.pending}
        <p>Undoing…</p>
      {:else}
        <p data-testid="undo-restored">Restored {task.undo.restored ?? 0} {task.undo.restored === 1 ? 'change' : 'changes'}.</p>
        {#if task.undo.failed && task.undo.failed.length > 0}
          <p class="danger-text">Could not undo {task.undo.failed.length}:</p>
          <ul data-testid="undo-failed">
            {#each task.undo.failed as f, i (i)}
              <li>Step {f.step}: {f.path} ({f.reason})</li>
            {/each}
          </ul>
        {/if}
      {/if}
    </div>
  {/if}

  {#if task.approval}
    <ApprovalView approval={task.approval} {connected} {decide} />
  {/if}

  {#if task.cards.length > 0}
    <ul class="plain" data-testid="cards">
      {#each task.cards as card (card.id)}
        <CardItem {card} />
      {/each}
    </ul>
  {:else}
    <p class="muted">No steps yet.</p>
  {/if}
</section>

<style>
  .head {
    justify-content: space-between;
    margin-bottom: var(--space-3);
  }
  .head h2 {
    margin: 0;
  }
</style>

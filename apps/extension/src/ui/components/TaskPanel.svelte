<script lang="ts">
  import type { CallPreview, Remember } from '../../shared/protocol.ts';
  import type { TaskView } from '../../shared/internal.ts';
  import { plural, taskLook, taskStateText } from '../lib/text.ts';
  import Alert from './Alert.svelte';
  import ApprovalView from './ApprovalView.svelte';
  import CardItem from './CardItem.svelte';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import SafeText from './SafeText.svelte';
  import { effectPaths, nativePathsIn } from '../lib/visible.ts';

  let {
    task,
    connected,
    decide,
    stop,
    undo,
  }: {
    task: TaskView;
    connected: boolean;
    decide: (calls: CallPreview[], allow: boolean, remember: Remember) => void;
    stop: () => void;
    undo: () => void;
  } = $props();

  const active = $derived(task.state === null || task.state === 'running' || task.state === 'waiting_approval' || task.state === 'paused');
  const undoable = $derived(!active && task.cards.some((c) => c.reversible && c.status === 'done'));
  const look = $derived(taskLook(task.state));
  // The paths this task's requests named, the open one included: text from the app names them.
  const paths = $derived([...(task.approval?.calls.flatMap((c) => effectPaths(c.effects)) ?? []), ...(task.paths ?? [])]);
</script>

<section class="task" data-testid="task" data-task-id={task.task} data-state={task.state ?? ''}>
  <header class="head">
    <h2 class="state" data-palette={look.palette} data-testid="task-state"><Glyph name={look.glyph} size={16} />{taskStateText(task.state)}</h2>
    <span class="spacer"></span>
    {#if active}
      <button type="button" class="btn btn-outline" data-testid="stop" onclick={stop}><Glyph name="stop" size={16} /> Stop</button>
    {/if}
    {#if undoable}
      <button type="button" class="btn btn-accent" data-testid="undo" disabled={!connected || task.undo?.pending === true} onclick={undo}
        ><Glyph name="undo" size={16} /> Undo this task</button
      >
    {/if}
  </header>
  {#if task.reason}<p class="sm muted"><SafeText value={nativePathsIn(task.reason, paths)} max={400} testid="task-reason" /></p>{/if}
  {#if task.error}<Alert text={nativePathsIn(task.error, paths)} lead="Not done." testid="task-error" code={task.errorCode ?? undefined} />{/if}

  {#if task.undo}
    <div class="undo-report well" data-testid="undo-report" role="status">
      {#if task.undo.pending}
        <p class="sm"><Glyph name="running" size={16} /> Undoing the changes of this task.</p>
      {:else}
        <p class="sm strong" data-testid="undo-restored">Restored {task.undo.restored ?? 0} {task.undo.restored === 1 ? 'change' : 'changes'}.</p>
        {#if task.undo.failed && task.undo.failed.length > 0}
          <p class="sm">Could not undo {plural(task.undo.failed.length + (task.undo.moreFailed ?? 0), 'change', 'changes')}:</p>
          <ul class="plain failed" data-testid="undo-failed">
            {#each task.undo.failed as f, i (i)}
              <li class="sm">
                <span class="muted">Step {f.step}</span>
                <PathText value={f.path} />
                <SafeText value={nativePathsIn(f.reason, [f.path, ...paths])} max={400} />
              </li>
            {/each}
          </ul>
        {/if}
        {#if task.undo.moreFailed}
          <p class="sm muted" data-testid="undo-more-failed">
            and {plural(task.undo.moreFailed, 'more change', 'more changes')} could not be undone. The Galamay app lists them all.
          </p>
        {/if}
      {/if}
    </div>
  {/if}

  {#if task.approval}
    <ApprovalView approval={task.approval} {connected} {decide} />
  {/if}

  <div class="steps">
    <h3 class="sm">Steps</h3>
    {#if task.cards.length > 0}
      <ul class="plain cards" data-testid="cards">
        {#each task.cards as card (card.id)}
          <CardItem {card} {paths} />
        {/each}
      </ul>
    {:else}
      <p class="sm muted">No steps yet.</p>
    {/if}
  </div>
</section>

<style>
  .task {
    display: grid;
    gap: var(--gm-space-4);
    min-width: 0;
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .state {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    font-size: var(--gm-size-lg);
    line-height: var(--gm-leading-lg);
  }

  .state > :global(svg) {
    color: var(--st-fg);
  }

  .state[data-palette='failed'] > :global(svg) {
    color: var(--gm-text);
  }

  .spacer {
    flex: 1;
  }

  .undo-report {
    display: grid;
    gap: var(--gm-space-2);
  }

  .undo-report p {
    display: flex;
    align-items: center;
    gap: var(--gm-space-2);
  }

  .failed {
    display: grid;
    gap: var(--gm-space-3);
  }

  .failed li {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .steps {
    display: grid;
    gap: var(--gm-space-3);
  }

  .cards {
    display: grid;
    gap: var(--gm-space-3);
  }
</style>

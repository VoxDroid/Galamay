<script lang="ts">
  import type { CallPreview, Remember } from '../../shared/protocol.ts';
  import { canUndo, taskActive, unconfirmed, type TaskView } from '../../shared/internal.ts';
  import { GONE_LOOK, GONE_TEXT, taskErrorAlertKind, taskLook, taskStateText, withdrawnText } from '../lib/text.ts';
  import Alert from './Alert.svelte';
  import ApprovalView from './ApprovalView.svelte';
  import CardItem from './CardItem.svelte';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import SafeText from './SafeText.svelte';
  import UndoTask from './UndoTask.svelte';
  import { effectPaths, nativePathsIn } from '../lib/visible.ts';
  import { say, tr, trn } from '../../generated/i18n/tr.ts';

  let {
    task,
    connected,
    session = null,
    decide,
    stop,
    undo,
    stopCall,
  }: {
    task: TaskView;
    connected: boolean;
    /** The current link session; what was shown for an open task from an earlier one is checked with the app first. */
    session?: string | null;
    decide: (calls: CallPreview[], allow: boolean, remember: Remember) => void;
    stop: () => void;
    undo: () => void;
    /** Stops one running call of a server the user connected. */
    stopCall?: ((callId: string) => void) | undefined;
  } = $props();

  const gone = $derived(task.gone === true);
  /** Steps the app holds in its History and not here. */
  const earlier = $derived(task.earlier ?? 0);
  const checking = $derived(unconfirmed(task, session));
  const active = $derived(taskActive(task));
  // Nothing more goes to the app for a task it no longer has: its History in the app can undo it.
  const undoable = $derived(canUndo(task));
  const look = $derived(gone ? GONE_LOOK : taskLook(task.state));
  // The paths this task's requests named, the open one included: text from the app names them.
  // The same list keeps the same array, so steps that name none of their own are not drawn again.
  let lastPaths: string[] = [];
  const paths = $derived.by(() => {
    const next = [...(task.approval?.calls.flatMap((c) => effectPaths(c.effects)) ?? []), ...(task.paths ?? [])];
    if (next.length === lastPaths.length && next.every((p, i) => p === lastPaths[i])) return lastPaths;
    lastPaths = next;
    return next;
  });
</script>

<section class="task" class:checking data-testid="task" data-task-id={task.task} data-state={gone ? 'gone' : (task.state ?? '')} data-checking={checking}>
  <header class="head">
    <h2 class="state" data-palette={look.palette} data-testid="task-state"><Glyph name={look.glyph} size={16} />{gone ? GONE_TEXT : taskStateText(task.state)}</h2>
    <span class="spacer"></span>
    {#if active}
      <button type="button" class="btn btn-outline" data-testid="stop" onclick={stop}><Glyph name="stop" size={16} />{` ${tr('Stop')}`}</button>
    {/if}
    {#if undoable}
      <!-- An open question belongs to the task it was asked about: another task starts without one. -->
      {#key task.task}<UndoTask {task} {connected} {undo} />{/key}
    {/if}
  </header>
  {#if checking && !task.approval}
    <p class="sm muted status-line" data-testid="task-checking" role="status">
      <Glyph name="waiting" size={16} />{connected
        ? tr('Checking with the Galamay app whether this task is still open.')
        : tr('The Galamay app is not connected. Whether this task is still open is checked once it is back.')}
    </p>
  {/if}
  {#if gone}
    <p class="sm" data-testid="task-gone">{tr('Galamay no longer has this task (it was closed or restarted). Nothing of it runs now. Ask the AI again if it should go on.')}</p>
  {/if}
  {#if task.withdrawn}
    <div class="withdrawn well" data-testid="approval-withdrawn" data-why={task.withdrawn} role="status">
      <p class="sm strong">{tr('Request withdrawn')}</p>
      <p class="sm">{withdrawnText(task.withdrawn)}</p>
    </div>
  {/if}
  {#if task.reason}<p class="sm muted"><SafeText value={nativePathsIn(say(task.reason), paths)} max={400} testid="task-reason" /></p>{/if}
  {#if task.error}<Alert kind={taskErrorAlertKind(task.errorCode)} text={nativePathsIn(say(task.error), paths)} testid="task-error" code={task.errorCode ?? undefined} />{/if}

  {#if task.undo}
    <div class="undo-report well" data-testid="undo-report" role="status">
      {#if task.undo.pending}
        <p class="sm"><Glyph name="running" size={16} />{` ${tr('Undoing the changes of this task.')}`}</p>
      {:else}
        <p class="sm strong" data-testid="undo-restored">{trn(task.undo.restored ?? 0, 'Restored {n} change.', 'Restored {n} changes.', { n: String(task.undo.restored ?? 0) })}</p>
        {#if task.undo.failed && task.undo.failed.length > 0}
          <p class="sm">{trn(task.undo.failed.length + (task.undo.moreFailed ?? 0), 'Could not undo {n} change:', 'Could not undo {n} changes:')}</p>
          <ul class="plain failed" data-testid="undo-failed">
            {#each task.undo.failed as f, i (i)}
              <li class="sm">
                <span class="muted">{tr('Step {step}', { step: f.step })}</span>
                <PathText value={f.path} copy={tr('Copy the path')} />
                <SafeText value={nativePathsIn(say(f.reason), [f.path, ...paths])} max={400} />
              </li>
            {/each}
          </ul>
        {/if}
        {#if task.undo.moreFailed}
          <p class="sm muted" data-testid="undo-more-failed">
            {trn(task.undo.moreFailed, 'and {n} more change could not be undone. The Galamay app lists them all.', 'and {n} more changes could not be undone. The Galamay app lists them all.')}
          </p>
        {/if}
      {/if}
    </div>
  {/if}

  {#if task.approval}
    <!-- One per task: the choices made in it (remember my answer) never carry over to another task's request. -->
    {#key task.task}
      <ApprovalView approval={task.approval} {connected} {checking} {decide} />
    {/key}
  {/if}

  <div class="steps">
    <h3 class="sm">{tr('Steps')}</h3>
    {#if earlier > 0}
      <p class="sm muted" data-testid="earlier-steps">
        {trn(earlier, "{n} earlier step is in the app's History, not here.", "{n} earlier steps are in the app's History, not here.")}
      </p>
    {/if}
    {#if task.cards.length > 0}
      <ul class="plain cards" data-testid="cards">
        {#each task.cards as card (card.id)}
          <CardItem {card} {paths} cards={task.cards} stopCall={stopCall && active ? () => stopCall(card.call_id) : undefined} />
        {/each}
      </ul>
    {:else}
      <p class="sm muted">{tr('No steps yet.')}</p>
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

  .status-line {
    display: flex;
    align-items: center;
    gap: var(--gm-space-2);
  }

  .withdrawn {
    display: grid;
    gap: var(--gm-space-1);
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

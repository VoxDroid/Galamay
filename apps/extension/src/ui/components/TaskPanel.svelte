<script lang="ts">
  // The task of the tab shown, from the top: a head that stays in view with
  // its state, time, Stop and what Galamay is doing; the question if one
  // waits; the AI's to-do list; the programs running in the chat; and the
  // steps, or, once it has ended, what it did first.
  import type { CallPreview, ProcessEntry, Remember } from '../../shared/protocol.ts';
  import { taskActive, unconfirmed, type TaskView } from '../../shared/internal.ts';
  import { activityText, ticks, type Activity } from '../../shared/activity.ts';
  import { GONE_LOOK, GONE_TEXT, durationText, taskErrorAlertKind, taskLook, taskStateText, withdrawnText } from '../lib/text.ts';
  import Alert from './Alert.svelte';
  import ApprovalView from './ApprovalView.svelte';
  import CardItem from './CardItem.svelte';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import ProcessesStrip from './ProcessesStrip.svelte';
  import Receipt from './Receipt.svelte';
  import SafeText from './SafeText.svelte';
  import TodoList from './TodoList.svelte';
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
    activity = null,
    sendNow,
    resume,
    processes = null,
    processNote,
    stopping,
    stopProcess,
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
    /** What Galamay is doing for the chat now. */
    activity?: Activity | null;
    /** Sends the results Galamay typed but could not send (a paused task that says so). */
    sendNow?: (() => void) | undefined;
    /** Lets a paused task go on, where the app allows it. */
    resume?: (() => void) | undefined;
    /** The programs of the chat shown. */
    processes?: { list: ProcessEntry[]; at: number } | null;
    processNote?: { process: string; text: string } | undefined;
    stopping?: string[] | undefined;
    stopProcess?: ((id: string) => void) | undefined;
  } = $props();

  const gone = $derived(task.gone === true);
  /** Steps the app holds in its History and not here. */
  const earlier = $derived(task.earlier ?? 0);
  const checking = $derived(unconfirmed(task, session));
  const active = $derived(taskActive(task));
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

  const ended = $derived(!active && !gone);
  /** What an ended task did is shown first, with its time. */
  const receipt = $derived(ended && task.cards.length > 0);
  // The task's time and a running call's seconds tick while it goes on.
  let now = $state(Date.now());
  const ticking = $derived((active && task.startedAt !== undefined) || ticks(activity));
  $effect(() => {
    if (!ticking) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
  const elapsed = $derived(task.startedAt === undefined || gone ? null : Math.max(0, (active ? now : (task.endedAt ?? task.updatedAt)) - task.startedAt));

  /** What Galamay is doing, when that says more than the state beside it. */
  const doing = $derived.by(() => {
    if (activity === null) return '';
    if (activity.kind === 'approval' && activity.text === undefined) return '';
    const words = activityText(activity, now, true);
    return words === taskStateText(task.state) ? '' : nativePathsIn(words, paths);
  });
  // A pause says why in the head: the same sentence is not said twice.
  const reason = $derived(task.reason === null ? '' : nativePathsIn(say(task.reason), paths));
  const reasonShown = $derived(reason !== '' && reason !== doing);

  const PROBLEMS = ['needs_approval', 'failed', 'blocked', 'denied', 'skipped'];
  // With a to-do list to show, the steps that only write or read it add nothing.
  const steps = $derived(task.todo === undefined ? task.cards : task.cards.filter((c) => !/^todo\.(write|read)$/.test(c.tool) || PROBLEMS.includes(c.status)));
  const trouble = $derived(task.cards.some((c) => c.status === 'failed' || c.status === 'blocked' || c.status === 'denied'));
</script>

<section class="task" class:checking data-testid="task" data-task-id={task.task} data-state={gone ? 'gone' : (task.state ?? '')} data-checking={checking}>
  <div class="top" data-testid="task-head">
    <header class="head">
      <div class="headline">
        <h2 class="state" data-palette={look.palette} data-testid="task-state"><Glyph name={look.glyph} size={16} />{gone ? GONE_TEXT : taskStateText(task.state)}</h2>
        {#if elapsed !== null && !receipt}<span class="sm muted elapsed" data-testid="task-elapsed">{durationText(elapsed)}</span>{/if}
      </div>
      {#if active}
        <button type="button" class="btn btn-outline" data-testid="stop" onclick={stop}><Glyph name="stop" size={16} />{` ${tr('Stop')}`}</button>
      {/if}
    </header>
    {#if activity && (doing !== '' || (activity.kind === 'paused' && (activity.sendNow === true || activity.canContinue === true)))}
      <div class="activity" data-testid="activity" data-kind={activity.kind}>
        {#if doing !== ''}
          <p class="sm line">
            {#if activity.kind !== 'paused'}<span class="spinner" aria-hidden="true"></span>{/if}
            <SafeText value={doing} max={400} testid="activity-text" />
          </p>
        {/if}
        {#if activity.kind === 'paused' && (activity.sendNow === true || activity.canContinue === true)}
          <div class="actions">
            {#if activity.sendNow === true}
              <button type="button" class="btn btn-outline" data-testid="send-now" onclick={sendNow}>{tr('Send now')}</button>
            {/if}
            {#if activity.canContinue === true}
              <button type="button" class="btn btn-outline" data-testid="continue" onclick={resume}>{tr('Continue')}</button>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  </div>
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
  {#if reasonShown}<p class="sm muted"><SafeText value={reason} max={400} testid="task-reason" /></p>{/if}
  {#if task.error}<Alert kind={taskErrorAlertKind(task.errorCode)} text={nativePathsIn(say(task.error), paths)} testid="task-error" code={task.errorCode ?? undefined} />{/if}

  {#if task.undo}
    <div class="undo-report well" data-testid="undo-report" role="status">
      {#if task.undo.pending}
        <p class="sm"><Glyph name="running" size={16} />{` ${tr('Undoing the changes of this task.')}`}</p>
      {:else}
        <p class="sm strong" data-testid="undo-restored">{trn(task.undo.restored ?? 0, 'Restored {n} change.', 'Restored {n} changes.', { n: String(task.undo.restored ?? 0) })}</p>
        {@const notUndone = (task.undo.failed ?? []).filter((f) => f.kept !== true)}
        {#if notUndone.length < (task.undo.failed ?? []).length}<p class="sm muted" data-testid="undo-kept">{tr('What commands and other programs did stays.')}</p>{/if}
        {#if notUndone.length > 0}
          <p class="sm">{trn(notUndone.length + (task.undo.moreFailed ?? 0), 'Could not undo {n} change:', 'Could not undo {n} changes:')}</p>
          <ul class="plain failed" data-testid="undo-failed">
            {#each notUndone as f, i (i)}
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

  {#if receipt}<Receipt {task} {connected} {undo} {elapsed} />{/if}

  {#if task.todo !== undefined}<TodoList items={task.todo} ended={!active} />{/if}

  {#if processes !== null && stopProcess}<ProcessesStrip {processes} note={processNote} {stopping} {connected} stop={stopProcess} />{/if}

  {#snippet list()}
    {#if earlier > 0}
      <p class="sm muted" data-testid="earlier-steps">
        {trn(earlier, "{n} earlier step is in the app's History, not here.", "{n} earlier steps are in the app's History, not here.")}
      </p>
    {/if}
    <ul class="plain cards" data-testid="cards">
      {#each steps as card (card.id)}
        <CardItem {card} {paths} cards={task.cards} stopCall={stopCall && active ? () => stopCall(card.call_id) : undefined} />
      {/each}
    </ul>
  {/snippet}

  {#if receipt}
    {#if steps.length > 0}
      <details class="all" data-testid="all-steps" open={trouble}>
        <summary class="sm strong">{tr('All steps')}</summary>
        <div class="steps">{@render list()}</div>
      </details>
    {/if}
  {:else}
    <div class="steps">
      <h3 class="sm">{tr('Steps')}</h3>
      {#if steps.length > 0 || earlier > 0}
        {@render list()}
      {:else}
        <p class="sm muted">{tr('No steps yet.')}</p>
      {/if}
    </div>
  {/if}
</section>

<style>
  .task {
    display: grid;
    gap: var(--gm-space-4);
    min-width: 0;
  }

  /* The head stays in view: Stop is one press away however far the steps go. */
  .top {
    position: sticky;
    top: 0;
    z-index: 3;
    display: grid;
    gap: var(--gm-space-2);
    padding: var(--gm-space-2) 0;
    margin: calc(-1 * var(--gm-space-2)) 0;
    background: var(--gm-bg);
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .elapsed {
    font-variant-numeric: tabular-nums;
  }

  .activity {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .line {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2);
  }

  .spinner {
    flex: none;
    width: 12px;
    height: 12px;
    margin-top: 3px;
    border: 2px solid var(--gm-line-strong);
    border-top-color: var(--gm-text);
    border-radius: 50%;
    animation: gm-spin 0.9s linear infinite;
  }

  @keyframes gm-spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* Reduced motion: a still ring, the words say the rest. */
  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
      border-top-color: var(--gm-line-strong);
    }
  }

  .all > summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  /* One line: a long state wraps inside its place, and Stop stays at the end. */
  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  /* The time goes under the state where there is no room beside it. */
  .headline {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--gm-space-3);
    min-width: 0;
  }

  .elapsed {
    white-space: nowrap;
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
    gap: var(--gm-space-2);
  }
</style>

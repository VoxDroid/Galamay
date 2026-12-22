<script lang="ts">
  // A task opened in the history: its request, state, steps from the journal,
  // undo of the whole task or one step, and the report of the last undo. It
  // names the chat the task came from and shows the task list the AI keeps
  // for that chat.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { HistoryRow } from '../lib/types.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import TodoListView from '../lib/components/TodoListView.svelte';
  import InstructionUseView from '../lib/components/InstructionUseView.svelte';
  import LiveLine from '../lib/components/LiveLine.svelte';
  import SiteCheck from '../lib/components/SiteCheck.svelte';
  import { instructionUseFor, todoListFor } from '../lib/chat.ts';
  import { refocus } from '../lib/focus.ts';
  import StepCard from './StepCard.svelte';
  import UndoReportView from './UndoReportView.svelte';
  import { FROM_PROGRAM, TASK_STATE_SENTENCE, reversibleStep, visibleProse, when } from '../lib/text.ts';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, row }: { app: AppState; row: HistoryRow } = $props();

  const journal = $derived(app.journals[row.task]);
  const loadError = $derived(app.journalErrors[row.task]);
  const report = $derived(app.undoReports[row.task]);
  const undoable = $derived(journal ? journal.filter((j) => j.status === 'done' && reversibleStep(j)).length : row.done);
  const undoBusy = $derived(app.busy.has(`undo:${row.task}`));
  // A task from before the task record kept its chat still has it on its steps.
  const chat = $derived(row.chat ?? journal?.find((j) => j.chat?.chat)?.chat ?? null);
  const todo = $derived(todoListFor(app.todoLists, chat));
  const uses = $derived(instructionUseFor(app.instructionUses, chat));
  // While a task is paused, the live line gives the reason with what to do about it.
  const reasonInLiveLine = $derived(row.live && row.activity?.kind === 'paused');

  let asking = $state(false);
  let undoButton = $state<HTMLButtonElement | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    const task = row.task;
    void app.openTask(task);
    return () => app.closeTask(task);
  });

  async function undo(step: number | null): Promise<void> {
    asking = false;
    const r = await app.undo(row.task, step);
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }

  async function stop(): Promise<void> {
    const r = await app.stopTask(row.task);
    error = r.ok ? null : r.error.message;
  }
</script>

<div class="detail" data-testid="task-detail">
  {#if row.goal}
    <div class="goal well"><SafeText value={row.goal} max={2000} /></div>
  {/if}
  <p class="sm">{TASK_STATE_SENTENCE[row.state]}</p>
  {#if row.live}<LiveLine {app} {row} />{/if}
  {#if row.reason && !reasonInLiveLine}
    <p class="sm muted">
      <SafeText value={say(row.reason)} max={600} />
      <CopyButton text={visibleProse(say(row.reason))} what={tr('Copy the reason')} testid="reason-copy" />
    </p>
  {/if}
  {#if row.tainted}
    <p class="sm tainted"><Glyph name="tainted" size={16} /> <span><Tr text="<b>Tainted.</b> File content was shown to the AI in this task, or it answered a message Galamay sent by itself, so every change after that asked for your answer.">{#snippet b(words)}<span class="strong">{words}</span>{/snippet}</Tr></span></p>
  {/if}
  {#if chat || row.tab != null}
    {#if chat?.site === 'program'}
      <p class="sm" data-testid="task-chat"><ChatName {chat} tab={row.tab ?? null} max={120} /></p>
      <p class="sm muted" data-testid="task-from-program">{FROM_PROGRAM}</p>
    {:else}
      <p class="sm" data-testid="task-chat"><span class="muted">{tr('From the chat')}</span> <ChatName {chat} tab={row.tab ?? null} max={120} />{#if chat?.model}<span class="muted" data-testid="task-model">{tr(', model {model}', { model: chat.model })}</span>{/if}</p>
    {/if}
  {/if}
  <SiteCheck {app} tab={row.tab ?? null} place="detail" />
  <p class="faint xs">{tr('Started {time}', { time: when(row.started_at) })} <span class="mono task-id">{row.task}</span></p>
  {#if todo}<TodoListView list={todo} />{/if}
  {#if uses}<InstructionUseView use={uses} />{/if}

  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="undo-error" />{/if}
  {#if report}<UndoReportView {report} />{/if}

  <div class="actions">
    {#if undoable > 0 && !asking}
      <button type="button" class="btn btn-accent" data-testid="undo-task" bind:this={undoButton} disabled={undoBusy} onclick={() => (asking = true)}
        ><Glyph name="undo" size={16} /> {undoable === 1 ? tr('Undo the change') : trn(undoable, 'Undo all {n} changes', 'Undo all {n} changes')}</button
      >
    {/if}
    {#if row.live}
      <button type="button" class="btn btn-outline" disabled={app.busy.has(`stop:${row.task}`)} onclick={stop}
        ><Glyph name="stop" size={16} /> {tr('Stop this task')}</button
      >
    {/if}
    {#if undoBusy}<span class="muted sm" role="status">{tr('Undoing')}</span>{/if}
  </div>
  {#if asking}
    <Confirm
      question={undoable === 1 ? tr('Undo the change this task made?') : trn(undoable, 'Undo all {n} changes this task made?', 'Undo all {n} changes this task made?')}
      confirmLabel={undoable === 1 ? tr('Undo the change') : trn(undoable, 'Undo {n} changes', 'Undo {n} changes')}
      cancelLabel={tr('Keep the changes')}
      changesFiles
      busy={undoBusy}
      testid="undo-task-confirm"
      onconfirm={() => void undo(null)}
      oncancel={() => {
        asking = false;
        refocus(() => undoButton);
      }}
    >
      {tr('Galamay puts the files back as they were before this task, newest change first. A file that was changed again since is left alone and listed in the report.')}
      {row.live ? tr('The task is stopped first.') : ''}
    </Confirm>
  {/if}

  <h3 class="strong steps-title">{tr('Steps')}</h3>
  {#if loadError}
    <Alert kind="failed" text={say(loadError)} />
  {:else if !journal}
    <p class="muted sm">{tr('Loading the steps.')}</p>
  {:else if journal.length === 0}
    <p class="muted sm" data-testid="no-steps">{tr('This task did not change any files.')}</p>
  {:else}
    <ol class="steps">
      {#each journal as entry (entry.step)}
        <StepCard {entry} cardPaths={app.stepPaths(row.task, entry.step, entry.call_id)} busy={undoBusy} onundo={(s: number) => void undo(s)} />
      {/each}
    </ol>
    <p class="faint xs">{tr('{steps}, {undone}.', { steps: trn(journal.length, '{n} step', '{n} steps'), undone: trn(journal.filter((j) => j.status === 'undone').length, '{n} undone', '{n} undone') })}</p>
  {/if}
</div>

<style>
  .detail {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4) 0 var(--gm-space-5) calc(var(--gm-space-4) + 100px);
    min-width: 0;
  }

  .goal {
    min-width: 0;
  }

  .tainted {
    display: flex;
    gap: var(--gm-space-2);
    align-items: flex-start;
    color: var(--gm-text);
  }

  .tainted :global(svg) {
    color: var(--gm-status-approval-fg);
    margin-top: 1px;
  }

  .task-id {
    margin-left: var(--gm-space-3);
    font-size: var(--gm-size-xs);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
    align-items: center;
  }

  .steps-title {
    margin: var(--gm-space-3) 0 0;
    font-size: var(--gm-size-md);
  }

  .steps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  @media (max-width: 860px) {
    .detail {
      padding-left: 0;
    }
  }
</style>

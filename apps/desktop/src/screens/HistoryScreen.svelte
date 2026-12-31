<script lang="ts">
  // Tasks, newest first, with their request, state, reason and time, as the
  // engine records them across restarts. A task opens in
  // place to show its steps and undo. Recovery notices after a crash come
  // first. A filter by words, by state and by the site of the chat narrows
  // the list in place. Each row names its chat: the site and the title.
  import type { AppState } from '../lib/state.svelte.ts';
  import Chip from '../lib/components/Chip.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import TaskDetail from './TaskDetail.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import { refocus } from '../lib/focus.ts';
  import { untrack } from 'svelte';
  import { STEP_LOOK, TASK_LOOK, when } from '../lib/text.ts';
  import ChatName from '../lib/components/ChatName.svelte';
  import { sitesIn } from '../lib/chat.ts';
  import { ANY_SITE, filterHistory, statesIn, type SiteFilter, type StateFilter } from '../lib/history.ts';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  /** Rows drawn at first; more on request, so a long history stays quick. */
  const PAGE = 100;
  let shown = $state(PAGE);
  let open = $state<string | null>(null);
  let recoveryError = $state<string | null>(null);
  const taskButtons: Record<string, HTMLButtonElement | undefined> = {};
  /** Words are cut by the row's height, not by a button inside the row's button. */
  const UNCUT = 20000;
  /** The recovered task whose Undo is being asked about. */
  let askingUndo = $state<string | null>(null);
  const undoButtons: Record<string, HTMLButtonElement | undefined> = {};

  let words = $state('');
  let stateFilter = $state<StateFilter>('all');
  let siteFilter = $state<SiteFilter>(ANY_SITE);
  const filtering = $derived(words.trim() !== '' || stateFilter !== 'all' || siteFilter !== ANY_SITE);
  const matching = $derived(filterHistory(app.history, words, stateFilter, siteFilter));
  const sites = $derived(sitesIn(app.history));
  const rows = $derived(matching.slice(0, shown));
  const states = $derived(statesIn(app.history));

  // A new filter starts again at the first page.
  function refilter(): void {
    shown = PAGE;
  }

  function clearFilter(): void {
    words = '';
    stateFilter = 'all';
    siteFilter = ANY_SITE;
    refilter();
  }
  const recoveredTasks = $derived([...new Set(app.recovery.steps.map((s) => s.task))]);

  function toggle(task: string): void {
    open = open === task ? null : task;
  }

  // Another page names the task to open: it is shown, whatever the filter and the page were.
  $effect(() => {
    const task = app.openedTask;
    if (task === null) return;
    untrack(() => {
      app.openedTask = null;
      const at = app.history.findIndex((r) => r.task === task);
      if (at < 0) return;
      clearFilter();
      shown = Math.max(PAGE, Math.ceil((at + 1) / PAGE) * PAGE);
      open = task;
      refocus(() => {
        const button = taskButtons[task];
        button?.scrollIntoView({ block: 'start' });
        return button;
      });
    });
  });

  async function undoRecovered(task: string): Promise<void> {
    askingUndo = null;
    const r = await app.undo(task, null);
    recoveryError = r.ok || r.error.code === 'busy' ? null : r.error.message;
    if (r.ok) open = task;
  }
</script>

<section aria-labelledby="history-title" class="screen">
  <h1 id="history-title" class="display d2">{tr('History')}</h1>

  {#if app.recovery.steps.length > 0 && !app.recoveryDismissed}
    <div class="recovery raised" data-testid="recovery">
      <p class="lg strong">{tr('Galamay was closed while it was changing files.')}</p>
      <p class="sm">
        {tr('When it started again it checked each change that was under way and finished the record. Here is what it found. You can undo these tasks if the result is not what you wanted.')}
      </p>
      {#if recoveryError}<Alert kind="failed" text={say(recoveryError)} ondismiss={() => (recoveryError = null)} />{/if}
      {#each recoveredTasks as task (task)}
        {@const goal = app.task(task)?.goal}
        {@const from = app.task(task)}
        <div class="rec-task">
          <p class="strong">
            {#if goal}<SafeText value={goal} max={200} oneLine />{:else}{tr('A task without a recorded request')}{/if}
          </p>
          {#if from?.chat}<p class="xs"><ChatName chat={from.chat} tab={from.tab ?? null} testid="recovery-chat" /></p>{/if}
          <ul class="rec-steps">
            {#each app.recovery.steps.filter((s) => s.task === task) as s (s.step)}
              <li class="sm">
                <Chip look={STEP_LOOK[s.status]} />
                <span class="untrusted"><SafeText value={say(s.summary)} max={200} oneLine /></span>
                <span class="muted untrusted"><SafeText value={s.tool.startsWith('mcp.') ? s.note : say(s.note)} max={300} /></span>
              </li>
            {/each}
          </ul>
          {#if askingUndo === task}
            <Confirm
              question={tr('Undo this task?')}
              confirmLabel={tr('Undo this task')}
              cancelLabel={tr('Keep the changes')}
              changesFiles
              busy={app.busy.has(`undo:${task}`)}
              testid="recovered-undo-confirm"
              onconfirm={() => void undoRecovered(task)}
              oncancel={() => {
                askingUndo = null;
                refocus(() => undoButtons[task]);
              }}
            >
              {tr('Galamay puts back the files it changed itself, newest change first. A file that was changed again since is left alone and listed in the report. What commands and other programs did stays. An undo cannot itself be undone.')}
            </Confirm>
          {:else}
            <button
              type="button"
              class="btn btn-accent"
              data-testid="recovered-undo"
              bind:this={undoButtons[task]}
              disabled={app.busy.has(`undo:${task}`)}
              onclick={() => (askingUndo = task)}><Glyph name="undo" size={16} /> {tr('Undo this task')}</button
            >
          {/if}
        </div>
      {/each}
      <div>
        <button type="button" class="text-btn sm" onclick={() => (app.recoveryDismissed = true)}>{tr('Dismiss')}</button>
      </div>
    </div>
  {/if}

  {#if app.history.length === 0}
    <div class="empty" data-testid="no-history">
      <p class="display d3">{tr('Nothing has happened yet.')}</p>
      <p class="lg muted">{tr('Every task an AI chat runs through Galamay is listed here, with each change it made and a way to undo it.')}</p>
    </div>
  {:else}
    <div class="filter" role="search" aria-label={tr('Filter the history')}>
      <label class="field">
        <span class="muted sm">{tr('Find')}</span>
        <input type="text" class="words find" data-testid="history-find" placeholder={tr("Words in the request, the reason or the chat's title")} autocomplete="off" spellcheck="false" bind:value={words} oninput={refilter} />
      </label>
      <label class="field">
        <span class="muted sm">{tr('State')}</span>
        <span class="select"><select data-testid="history-state" bind:value={stateFilter} onchange={refilter}>
          <option value="all">{tr('Any state')}</option>
          {#each states as s (s.state)}
            <option {...{ value: s.state }}>{`${TASK_LOOK[s.state].word} (${String(s.count)})`}</option>
          {/each}
        </select></span>
      </label>
      <label class="field">
        <span class="muted sm">{tr('Site')}</span>
        <span class="select"><select data-testid="history-site" bind:value={siteFilter} onchange={refilter}>
          <option {...{ value: ANY_SITE }}>{tr('Any site')}</option>
          {#each sites as s (s.site)}
            <option {...{ value: s.site }}>{`${s.name} (${String(s.count)})`}</option>
          {/each}
        </select></span>
      </label>
      {#if filtering}
        <button type="button" class="text-btn sm" data-testid="history-clear" onclick={clearFilter}>{tr('Clear')}</button>
      {/if}
    </div>
    <p class="muted sm" data-testid="history-count" role="status">
      {#if filtering}
        {matching.length === 0 ? tr('No task matches.') : trn(app.history.length, '{shown} of {n} task, newest first.', '{shown} of {n} tasks, newest first.', { shown: String(matching.length) })}
      {:else}
        {trn(app.history.length, '{n} task, newest first.', '{n} tasks, newest first.')}
      {/if}
    </p>
    <ol class="list" data-testid="history-list">
      {#each rows as row (row.task)}
        {@const look = TASK_LOOK[row.state]}
        <li class="item" data-testid="history-row" data-task={row.task} data-state={row.state}>
          <button type="button" class="row-btn" aria-expanded={open === row.task} bind:this={taskButtons[row.task]} onclick={() => toggle(row.task)}>
            <span class="time faint xs">{when(row.started_at)}</span>
            <span class="goal">
              <span class="title">{#if row.goal}<SafeText value={row.goal} max={UNCUT} oneLine />{:else}<span class="muted">{tr('No request was recorded')}</span>{/if}</span>
              {#if row.chat || row.tab != null}
                <span class="from xs"><ChatName chat={row.chat} tab={row.tab ?? null} testid="history-chat" /></span>
              {/if}
              <span class="counts faint xs">
                {#if row.steps === 0}{tr('no file changes')}{:else}{trn(row.steps, '{n} step', '{n} steps')}{#if row.undone > 0}{tr(', {undone} undone', { undone: String(row.undone) })}{/if}{/if}{#if row.todo}<span data-testid="history-todo">{tr(', to-do {done} of {total}', { done: String(row.todo.done), total: String(row.todo.total) })}</span>{/if}
                {#if row.recovered}{tr(', interrupted by a crash')}{/if}
              </span>
              {#if row.reason && row.state !== 'done'}
                <span class="reason muted sm" data-testid="history-reason"><SafeText value={say(row.reason)} max={UNCUT} oneLine /></span>
              {/if}
            </span>
            <Chip {look} />
            <span class="chev muted" class:open={open === row.task}><Glyph name="expand" size={16} /></span>
          </button>
          {#if open === row.task}
            <TaskDetail {app} {row} />
          {/if}
        </li>
      {/each}
    </ol>
    {#if matching.length > shown}
      <div>
        <button type="button" class="btn btn-outline" data-testid="show-more" onclick={() => (shown += PAGE)}
          >{trn(Math.min(PAGE, matching.length - shown), 'Show {n} more', 'Show {n} more')}</button
        >
      </div>
    {/if}
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .filter {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--gm-space-4);
  }

  .field {
    display: grid;
    gap: var(--gm-space-1);
  }

  .field:first-child {
    flex: 1 1 280px;
    max-width: 440px;
  }

  .recovery {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-5);
  }

  .rec-task {
    display: grid;
    gap: var(--gm-space-3);
    justify-items: start;
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .rec-steps {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .rec-steps li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .empty {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
    padding-top: var(--gm-space-5);
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .item {
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .row-btn {
    width: 100%;
    display: grid;
    grid-template-columns: 9.6em minmax(0, 1fr) auto 16px;
    align-items: start;
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  /* A long request or reason takes two lines here; the opened task has all of it. */
  .title,
  .reason {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }

  .row-btn:hover .title {
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 3px;
  }

  .time {
    padding-top: 2px;
  }

  /* In a narrow window the time stands over the request, which keeps the width. */
  @media (max-width: 860px) {
    .row-btn {
      grid-template-columns: minmax(0, 1fr) auto 16px;
      row-gap: var(--gm-space-1);
    }

    .time {
      grid-column: 1 / -1;
    }
  }

  .goal {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .counts {
    font-weight: var(--gm-weight-regular);
  }

  .reason,
  .from {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .chev {
    display: inline-flex;
    padding-top: 2px;
    transition: transform var(--gm-dur-reach) var(--gm-ease-reach);
  }

  .chev.open {
    transform: rotate(180deg);
  }
</style>

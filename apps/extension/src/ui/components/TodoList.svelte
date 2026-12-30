<script lang="ts">
  // The AI's to-do list for a task (`task_state.todo`): how many are done,
  // the arm of suckers, and the items. The one being done is in strong text,
  // done ones are quiet. A long list folds: done ones into one line, at most
  // five open ones, then "N more". Its words are the AI's, shown as text.
  import type { TodoItem, TodoStatus } from '../../shared/protocol.ts';
  import SafeText from './SafeText.svelte';
  import Suckers from './Suckers.svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  /** `ended`: the task is over, so nothing is being done any more. */
  let { items, ended }: { items: readonly TodoItem[]; ended: boolean } = $props();

  /** From this many items on, the list folds. */
  const LONG = 7;
  const OPEN = 5;

  interface Row {
    text: string;
    status: TodoStatus;
    at: number;
  }
  const rows = $derived<Row[]>(items.map((i, at) => ({ text: i.text, status: ended && i.status === 'doing' ? 'todo' : i.status, at })));
  const done = $derived(rows.filter((r) => r.status === 'done'));
  const long = $derived(rows.length >= LONG);
  // The one being done stays in view, whatever stands before it.
  const open = $derived([...rows.filter((r) => r.status === 'doing'), ...rows.filter((r) => r.status === 'todo')]);
  const shown = $derived(long ? open.slice(0, OPEN).sort((a, b) => a.at - b.at) : rows);
  const more = $derived(long ? open.slice(OPEN).sort((a, b) => a.at - b.at) : []);

  const WORDS: Record<TodoStatus, string> = { done: tr('done'), doing: tr('in progress'), todo: tr('to do') };
</script>

{#snippet list(of: readonly Row[])}
  <ul class="plain items">
    {#each of as r (r.at)}
      <li class="item sm" class:strong={r.status === 'doing'} class:muted={r.status === 'done'} data-testid="todo-item" data-status={r.status}>
        <span class={`mark ${r.status}`} aria-hidden="true"></span>
        <span class="visually-hidden">{`${WORDS[r.status]}: `}</span>
        <SafeText value={r.text} max={300} />
      </li>
    {/each}
  </ul>
{/snippet}

<section class="todo" data-testid="todo" aria-label={tr('The AI\'s to-do list')}>
  <header class="top">
    <h3 class="count" data-testid="todo-count">{tr('{done} of {total}', { done: done.length, total: rows.length })}</h3>
    <Suckers statuses={rows.map((r) => r.status)} />
  </header>
  {#if long && done.length > 0}
    <details class="fold" data-testid="todo-done">
      <summary class="sm muted">{trn(done.length, '{n} done', '{n} done')}</summary>
      {@render list(done)}
    </details>
  {/if}
  {@render list(shown)}
  {#if more.length > 0}
    <details class="fold" data-testid="todo-more">
      <summary class="sm muted">{trn(more.length, '{n} more', '{n} more')}</summary>
      {@render list(more)}
    </details>
  {/if}
</section>

<style>
  .todo {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-2) var(--gm-space-4);
    min-width: 0;
  }

  .count {
    font-size: var(--gm-size-lg);
    line-height: var(--gm-leading-lg);
    font-variant-numeric: tabular-nums;
  }

  .items {
    display: grid;
    gap: var(--gm-space-1);
  }

  .item {
    display: grid;
    grid-template-columns: 12px minmax(0, 1fr);
    gap: var(--gm-space-3);
    align-items: baseline;
  }

  /* A sucker beside each item: filled when done, ringed where the AI is, hollow while to do. */
  .mark {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    border: 1.5px solid var(--gm-line-strong);
    align-self: start;
    margin-top: 4px;
  }

  .mark.done {
    background: var(--gm-text-muted);
    border-color: var(--gm-text-muted);
  }

  .mark.doing {
    border: 3px solid var(--gm-accent);
    width: 12px;
    height: 12px;
    margin-top: 3px;
  }

  .fold > summary {
    cursor: pointer;
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
</style>

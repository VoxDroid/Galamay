<script lang="ts">
  // The task list an AI keeps for one chat (todo.write). Read only: the AI
  // writes it, Galamay shows it. Each item has its status as a word beside
  // the glyph that state has everywhere else; the item's text is the AI's,
  // so it is shown as text only.
  import Chip from './Chip.svelte';
  import SafeText from './SafeText.svelte';
  import { todoLook } from '../text.ts';
  import type { TodoList } from '../types.ts';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { list }: { list: TodoList } = $props();

  const done = $derived(list.items.filter((i) => i.status === 'done').length);
</script>

<div class="todo" data-testid="todo-list">
  <p class="sm strong">{tr("The AI's task list for this chat")}</p>
  <p class="xs muted" data-testid="todo-count">
    {trn(
      list.items.length,
      '{done} of {n} item done. The AI writes this list for itself; it cannot be changed here.',
      '{done} of {n} items done. The AI writes this list for itself; it cannot be changed here.',
      { done: String(done) },
    )}
  </p>
  <ol class="items">
    {#each list.items as item, i (i)}
      <li class="sm" data-testid="todo-item" data-status={item.status}>
        <Chip look={todoLook(item.status)} />
        <span class="text"><SafeText value={item.text} max={300} oneLine /></span>
      </li>
    {/each}
  </ol>
</div>

<style>
  .todo {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .items {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .items li {
    display: grid;
    grid-template-columns: 112px minmax(0, 1fr);
    align-items: start;
    justify-items: start;
    gap: var(--gm-space-3);
  }

  .text {
    min-width: 0;
    padding-top: 2px;
  }
</style>

<script lang="ts">
  // The task list an AI keeps for one chat (todo.write). Read only: the AI
  // writes it, Galamay shows it. The arm reaches down along the finished
  // items and curls round the one being done, so how far the work is can be
  // seen without reading. Each line says its state in a word as well, for
  // those who do not see the arm. An item's text is the AI's: text only.
  import SafeText from './SafeText.svelte';
  import { curl, pictureOf, root, through, type ArmPart, type Sucker } from '../todo.ts';
  import type { TodoList } from '../types.ts';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { list, live = false }: { list: TodoList; live?: boolean } = $props();

  let all = $state(false);
  const p = $derived(pictureOf(list.items, live, all));
  const tip = $derived(p.rows.findIndex((r) => r.arm === 'tip'));
  const WORDS = { done: tr('done'), doing: tr('in progress'), todo: tr('to do') };
</script>

{#snippet drawn(part: ArmPart)}
  <path class="body" d={part.body} /><path class="under" d={part.under} /><path class="edge" d={part.edges} />
{/snippet}
{#snippet round(s: Sucker, place: string)}
  <span class={`sucker ${place}`} style:left={`${s.x.toFixed(1)}px`} style:width={`${s.size.toFixed(1)}px`} style:height={`${s.size.toFixed(1)}px`}></span>
{/snippet}

<div class="todo" data-testid="todo-list" data-live={live}>
  {#if tip !== -1}
    <svg class="root" aria-hidden="true"><g>{@render drawn(root(tip))}</g></svg>
  {/if}
  <p class="count" data-testid="todo-count">
    <span class="display d1">{tr('{done} of {n}', { done: String(p.done), n: String(p.total) })}</span>
    <span class="visually-hidden">{tr('done on the to-do list of the AI')}</span>
  </p>
  <ol class="items">
    {#each p.rows as row, k (row.at)}
      <li data-testid="todo-item" data-status={row.mark} data-arm={row.arm}>
        <span class="gutter" aria-hidden="true">
          {#if row.arm === 'through'}
            {@const arm = through(k, tip)}
            <svg class="run" viewBox="0 0 40 100" preserveAspectRatio="none">{@render drawn(arm)}</svg>
            {@render round(arm.at, 'level')}
            {@render round(arm.below, 'between')}
          {:else if row.arm === 'tip'}
            {@const end = curl(k, tip)}
            <svg class="tip" viewBox="0 0 40 34">{@render drawn(end)}</svg>
            <span class="held"></span>
          {:else}
            <span class="open"></span>
          {/if}
        </span>
        <span class="text">
          {#if row.at === -1}
            <button type="button" class="text-btn sm fold" data-testid="todo-show-done" onclick={() => (all = true)}>{trn(p.foldedDone, '{n} done', '{n} done')}</button>
          {:else}
            <SafeText value={row.text} max={300} oneLine /><span class="visually-hidden">{`, ${WORDS[row.mark]}`}</span>
          {/if}
        </span>
      </li>
    {/each}
  </ol>
  {#if p.foldedAhead > 0}
    <button type="button" class="text-btn sm more" data-testid="todo-show-more" onclick={() => (all = true)}>{trn(p.foldedAhead, '{n} more', '{n} more')}</button>
  {/if}
</div>

<style>
  /* How far left of the list the arm begins: a card gives the way to its edge. */
  .todo {
    --from: var(--todo-reach, 0px);
    position: relative;
    min-width: 0;
  }

  .count {
    display: flex;
    align-items: center;
    min-height: 34px;
    padding-left: calc(40px + var(--gm-space-3));
  }

  .items {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  li {
    position: relative;
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr);
    gap: var(--gm-space-3);
    color: var(--gm-text);
  }

  .gutter {
    position: relative;
    min-height: 34px;
  }

  .root,
  .run,
  .tip {
    position: absolute;
    left: 0;
    top: 0;
    width: 40px;
  }

  .root {
    left: calc(-1 * var(--from));
    width: calc(40px + var(--from));
    height: 34.5px;
    overflow: hidden;
  }

  .root g {
    transform: translateX(var(--from));
  }

  /* Half a pixel over the next line, so no seam shows between two. */
  .run {
    height: calc(100% + 0.5px);
  }

  .tip {
    height: 34px;
    overflow: visible;
  }

  .body {
    fill: var(--gm-pigment-madder);
  }

  .under {
    fill: var(--gm-pigment-blush);
  }

  .edge {
    fill: none;
    stroke: var(--gm-pigment-ink);
    stroke-width: 1.5;
    stroke-linejoin: round;
    vector-effect: non-scaling-stroke;
  }

  .sucker,
  .held,
  .open {
    position: absolute;
    top: 17px;
    border-radius: 50%;
    transform: translate(-50%, -50%);
  }

  .sucker {
    z-index: 1;
    background: radial-gradient(circle, var(--gm-pigment-blush) 0 22%, var(--gm-pigment-sucker) 30%);
    box-shadow: 0 0 0 1px var(--gm-pigment-ink);
  }

  .sucker.between {
    top: 100%;
  }

  .held {
    left: 17.6px;
    top: 18px;
    width: 8px;
    height: 8px;
    background: var(--gm-text);
  }

  .open {
    left: 17.6px;
    width: 9px;
    height: 9px;
    border: 1.5px solid var(--gm-line-strong);
  }

  li[data-status='done'][data-arm='ahead'] .open {
    background: var(--gm-text-muted);
    border-color: var(--gm-text-muted);
  }

  /* The middle of the first line of text is level with the sucker. */
  .text {
    min-width: 0;
    padding: calc(17px - var(--gm-leading-md) / 2) 0;
  }

  li[data-status='done'] .text {
    color: var(--gm-text-faint);
  }

  li[data-status='todo'] .text {
    color: var(--gm-text-muted);
  }

  li[data-status='doing'] .text {
    font-weight: var(--gm-weight-strong);
  }

  .fold {
    min-height: var(--gm-leading-md);
    color: inherit;
  }

  .more {
    margin-left: calc(40px + var(--gm-space-3) - var(--gm-space-1));
    color: var(--gm-text-muted);
  }

  .todo[data-live='true'] li[data-status='doing'] .held {
    animation: held var(--gm-dur-wave) var(--gm-ease-reach) infinite alternate;
  }

  @keyframes held {
    to {
      transform: translate(-50%, -50%) scale(1.35);
    }
  }

  :global(:root:is([data-motion='still'], [data-motion='simple'])) .held {
    animation: none !important;
  }

  @media (prefers-reduced-motion: reduce) {
    .held {
      animation: none !important;
    }
  }
</style>

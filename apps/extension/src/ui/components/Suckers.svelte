<script lang="ts">
  // A to-do list as an arm of the octopus: one sucker for each item, filled
  // when done, ringed where the AI is, hollow while to do. A picture only:
  // the numbers and the words beside it say the same.
  import type { TodoStatus } from '../../shared/protocol.ts';
  import { suckerSpots } from '../lib/suckers.ts';

  let { statuses }: { statuses: readonly TodoStatus[] } = $props();

  const spots = $derived(suckerSpots(statuses));
  const end = $derived(spots.at(-1)?.x ?? 0);
</script>

<svg class="arm" viewBox={`0 0 ${String(end + 22)} 22`} width={end + 22} height="22" aria-hidden="true" focusable="false" data-testid="suckers">
  <!-- The arm: thick at its root, thin at the tip, which curls. -->
  <path class="flesh" d={`M0 2C${String(end * 0.35)} 1 ${String(end * 0.7)} 7 ${String(end + 8)} 8C${String(end + 17)} 9 ${String(end + 21)} 4 ${String(end + 17)} 2C${String(end + 14)} 1 ${String(end + 13)} 4 ${String(end + 15)} 5C${String(end + 14)} 5 ${String(end + 11)} 3 ${String(end + 14)} 1C${String(end + 18)} -1 ${String(end + 23)} 3 ${String(end + 21)} 8C${String(end + 19)} 13 ${String(end + 13)} 13 ${String(end + 7)} 13C${String(end * 0.65)} 13 ${String(end * 0.3)} 12 0 14Z`} />
  {#each spots as s, i (i)}
    <circle class={`sucker ${s.status}`} data-status={s.status} cx={s.x} cy={s.y} r={s.r} />
    {#if s.status === 'doing'}<circle class="heart" cx={s.x} cy={s.y} r={s.r * 0.36} />{:else}<circle class={`cup ${s.status}`} cx={s.x} cy={s.y} r={s.r * 0.36} />{/if}
  {/each}
</svg>

<style>
  .arm {
    display: block;
    max-width: 100%;
    height: auto;
    overflow: visible;
  }

  .flesh {
    fill: var(--gm-sunk);
    stroke: var(--gm-line-strong);
    stroke-width: 1;
  }

  .sucker {
    stroke-width: 1.5;
  }

  .sucker.done {
    fill: var(--gm-text);
    stroke: var(--gm-text);
  }

  .sucker.todo {
    fill: var(--gm-bg);
    stroke: var(--gm-line-strong);
  }

  .sucker.doing {
    fill: var(--gm-bg);
    stroke: var(--gm-accent);
    stroke-width: 2.5;
  }

  .cup.done {
    fill: var(--gm-bg);
  }

  .cup.todo {
    fill: none;
  }

  .heart {
    fill: var(--gm-accent);
    animation: gm-heart 1.8s ease-in-out infinite;
  }

  @keyframes gm-heart {
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .heart {
      animation: none;
    }
  }
</style>

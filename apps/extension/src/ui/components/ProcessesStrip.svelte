<script lang="ts">
  // The commands the AI started in this chat, as the app last named them:
  // each one's id, its command (shortened by the app), its state in the
  // app's words, and how long it has run. A running one's time goes on
  // locally between the app's updates. Display only: a process is stopped in
  // the Galamay app.
  import type { ProcessEntry } from '../../shared/protocol.ts';
  import { durationText } from '../lib/text.ts';
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let { processes }: { processes: { list: ProcessEntry[]; at: number } } = $props();

  let now = $state(Date.now());
  const anyRunning = $derived(processes.list.some((p) => p.running));
  $effect(() => {
    if (!anyRunning) return;
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
  const elapsed = (p: ProcessEntry): number => p.running_ms + (p.running ? Math.max(0, now - processes.at) : 0);
</script>

{#if processes.list.length > 0}
  <section class="procs" data-testid="processes" aria-label={tr('Commands in this chat')}>
    <p class="sm strong">{tr('Commands in this chat')}</p>
    <ul class="plain list">
      {#each processes.list as p (p.id)}
        <li class="item sm" data-testid="process" data-id={p.id} data-running={p.running ? 'true' : 'false'}>
          <span class="state" data-palette={p.running ? 'running' : 'waiting'}><Glyph name={p.running ? 'running' : 'done'} size={16} /></span>
          <span class="id strong mono">{p.id}</span>
          <span class="cmd mono"><SafeText value={p.command} max={256} /></span>
          <span class="muted" data-testid="process-state"><SafeText value={say(p.state)} max={200} /></span>
          <span class="muted time" data-testid="process-time">{durationText(elapsed(p))}</span>
        </li>
      {/each}
    </ul>
    <p class="sm muted">{tr('Stop a command in the Galamay app.')}</p>
  </section>
{/if}

<style>
  .procs {
    display: grid;
    gap: var(--gm-space-2);
  }

  .list {
    display: grid;
    gap: var(--gm-space-1);
  }

  .item {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-1) var(--gm-space-2);
    min-width: 0;
  }

  .state {
    align-self: center;
    display: inline-flex;
  }

  .cmd {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .time {
    font-variant-numeric: tabular-nums;
  }
</style>

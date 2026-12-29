<script lang="ts">
  // A program of the AI in one line, where the work it belongs to is shown:
  // what it is, how long it runs, its page if it serves one, and Stop. The
  // rest is on Running, one click on the name away.
  import type { AppState } from '../state.svelte.ts';
  import type { ProcessInfo } from '../types.ts';
  import { programWords } from '../programs.ts';
  import { duration } from '../text.ts';
  import Alert from './Alert.svelte';
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';
  import { onMount } from 'svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let { app, program: p }: { app: AppState; program: ProcessInfo } = $props();

  let now = $state(Date.now());
  let error = $state<string | null>(null);

  onMount(() => {
    const id = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(id);
  });

  async function stop(): Promise<void> {
    const r = await app.stopProcess(p.id);
    error = r.ok ? null : r.error.message;
  }

  async function page(port: number): Promise<void> {
    const r = await app.openPort(port);
    error = r.ok ? null : r.error.message;
  }
</script>

<li class="program" data-testid="home-program">
  <button type="button" class="name mono" data-testid="home-program-open" onclick={() => app.showProcess(p.id)}><SafeText value={programWords(p)} max={90} oneLine /></button>
  <span class="xs muted time">{duration(now - p.started_at)}</span>
  {#each [...new Set((p.ports ?? []).map((x) => x.port))].slice(0, 2) as port (port)}
    <button type="button" class="text-btn sm" data-testid="home-program-port" onclick={() => void page(port)}>{`localhost:${String(port)}`}</button>
  {/each}
  <button
    type="button"
    class="stop text-btn sm"
    data-testid="home-program-stop"
    aria-label={tr('Stop {program}', { program: programWords(p) })}
    disabled={app.busy.has(`process:${p.id}`)}
    onclick={() => void stop()}><Glyph name="stop" size={16} /> {tr('Stop')}</button
  >
  {#if error}<div class="wide"><Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="home-program-error" /></div>{/if}
</li>

<style>
  .program {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: var(--gm-space-4);
    min-width: 0;
  }

  .name {
    min-width: 0;
    max-width: 100%;
    min-height: var(--gm-hit-min);
    padding: 0;
    border: 0;
    background: none;
    color: var(--gm-text);
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }

  .name:hover {
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .name:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .time {
    font-weight: var(--gm-weight-regular);
  }

  .stop {
    margin-left: auto;
  }

  .wide {
    flex: 1 0 100%;
  }
</style>

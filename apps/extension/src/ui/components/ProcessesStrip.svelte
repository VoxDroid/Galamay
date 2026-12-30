<script lang="ts">
  // The programs the AI started in this chat, as the app last named them: a
  // running one with its time, which goes on locally between the app's
  // updates, and Stop; ended ones folded away. The app stops a program only
  // for the tab of its chat.
  import type { ProcessEntry } from '../../shared/protocol.ts';
  import { tick } from 'svelte';
  import { durationText, processEnd } from '../lib/text.ts';
  import type { GlyphName } from '../../generated/glyphs.ts';
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';
  import { say, tr, trn } from '../../generated/i18n/tr.ts';

  let {
    processes,
    note,
    stopping = [],
    connected = true,
    stop,
  }: {
    processes: { list: ProcessEntry[]; at: number };
    /** Why a program was not stopped. */
    note?: { process: string; text: string } | undefined;
    /** The programs a Stop is out for and not answered yet. */
    stopping?: string[] | undefined;
    connected?: boolean;
    stop: (id: string) => void;
  } = $props();

  let now = $state(Date.now());
  const running = $derived(processes.list.filter((p) => p.running));
  const ended = $derived(processes.list.filter((p) => !p.running));
  let section = $state<HTMLElement>();
  // A program that ends moves into the folded list and takes its Stop along: a focus on that goes to the section, not to nowhere.
  $effect.pre(() => {
    const ids = running.map((p) => p.id);
    const held = (document.activeElement as HTMLElement | null)?.dataset['stop'];
    if (held !== undefined && section?.contains(document.activeElement) && !ids.includes(held)) void tick().then(() => section?.focus());
  });
  $effect(() => {
    if (running.length === 0) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
  const elapsed = (p: ProcessEntry): number => p.running_ms + (p.running ? Math.max(0, now - processes.at) : 0);

  /** Red only for a real failure; a program stopped on purpose is quiet. */
  const LOOK: Record<'running' | 'ok' | 'failed' | 'stopped', { palette: string; glyph: GlyphName }> = {
    running: { palette: 'running', glyph: 'running' },
    ok: { palette: 'done', glyph: 'done' },
    failed: { palette: 'failed', glyph: 'failed' },
    stopped: { palette: 'waiting', glyph: 'stop' },
  };
  const look = (p: ProcessEntry): { palette: string; glyph: GlyphName } => LOOK[p.running ? 'running' : processEnd(p)];
</script>

{#snippet row(p: ProcessEntry)}
  <li class="item sm" data-testid="process" data-id={p.id} data-running={p.running ? 'true' : 'false'}>
    <span class="mark" data-palette={look(p).palette}><Glyph name={look(p).glyph} size={16} /></span>
    <span class="what">
      <span class="cmd mono"><SafeText value={p.command} max={256} /></span>
      <span class="muted about"
        ><span data-testid="process-state"><SafeText value={say(p.state)} max={200} /></span>
        <span class="time" data-testid="process-time">{durationText(elapsed(p))}</span></span
      >
    </span>
    {#if p.running}
      {@const asked = stopping.includes(p.id)}
      <!-- Not `disabled` while it is being stopped: the focus stays on it. -->
      <button
        type="button"
        class="btn btn-outline"
        data-testid="process-stop"
        data-stop={p.id}
        aria-label={asked ? tr('Stopping {command}', { command: p.command.slice(0, 80) }) : tr('Stop {command}', { command: p.command.slice(0, 80) })}
        aria-disabled={asked}
        disabled={!connected}
        onclick={() => {
          if (!asked) stop(p.id);
        }}>{asked ? tr('Stopping') : tr('Stop')}</button
      >
    {/if}
    {#if note?.process === p.id}<p class="note" role="status" data-testid="process-note">{say(note.text)}</p>{/if}
  </li>
{/snippet}

{#if processes.list.length > 0}
  <section class="procs" bind:this={section} tabindex="-1" data-testid="processes" aria-label={tr('Programs running in this chat')}>
    {#if running.length > 0}
      <ul class="plain list">
        {#each running as p (p.id)}{@render row(p)}{/each}
      </ul>
    {/if}
    {#if ended.length > 0}
      <details data-testid="processes-ended">
        <summary class="sm muted">{trn(ended.length, '{n} program ended', '{n} programs ended')}</summary>
        <ul class="plain list">
          {#each ended as p (p.id)}{@render row(p)}{/each}
        </ul>
      </details>
    {/if}
  </section>
{/if}

<style>
  .procs {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .list {
    display: grid;
    gap: var(--gm-space-2);
  }

  .item {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) auto;
    align-items: start;
    gap: var(--gm-space-1) var(--gm-space-3);
  }

  .mark {
    display: inline-flex;
    margin-top: 2px;
    color: var(--st-mark);
  }

  .what {
    display: grid;
    min-width: 0;
  }

  .cmd {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .about {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--gm-space-3);
  }

  .time {
    font-variant-numeric: tabular-nums;
  }

  .note {
    grid-column: 2 / -1;
  }

  button[aria-disabled='true'] {
    opacity: 0.6;
    cursor: default;
  }

  summary {
    cursor: pointer;
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
</style>

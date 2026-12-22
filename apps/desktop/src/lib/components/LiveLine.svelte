<script lang="ts">
  // What Galamay is doing for an open task right now: the engine's own
  // sentence, and under it each call that runs, with how long it has run
  // (counted here, from when the engine says it started), the progress its
  // tool server reported, and how long Galamay still waits for it. A running
  // call of a tool server can be stopped on its own, after a question, as a
  // process is. A paused task says why and has Continue.
  //
  // The sentence, a call's summary and a server's progress message come from
  // an AI or a server: they are shown as text only.
  import type { AppState } from '../state.svelte.ts';
  import type { Card, HistoryRow } from '../types.ts';
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';
  import Confirm from './Confirm.svelte';
  import Alert from './Alert.svelte';
  import { refocus } from '../focus.ts';
  import { TAB_HIDDEN_WORDS, duration, isServerTool, progressFraction, progressText } from '../text.ts';
  import { say, tr } from '../../generated/i18n/tr.ts';
  import Tr from '../../generated/i18n/Tr.svelte';

  let { app, row }: { app: AppState; row: HistoryRow } = $props();

  const activity = $derived(row.activity ?? null);
  const kind = $derived(activity?.kind ?? (row.state === 'paused' ? 'paused' : null));
  const paused = $derived(row.state === 'paused' || kind === 'paused');
  /** Galamay itself is at work; in the other kinds it waits for someone. */
  const working = $derived(kind === 'planning' || kind === 'running' || kind === 'typing_results');
  const sentence = $derived(say(activity?.text.trim() ?? '') || (paused ? (row.reason == null ? tr('This task is paused.') : say(row.reason)) : ''));
  const calls = $derived(app.runningCalls[row.task] ?? []);
  /** The chat waits because its tab is hidden: the same sentence everywhere. */
  const tabHidden = $derived(row.live && activity?.why === 'tab_hidden');

  let now = $state(Date.now());
  $effect(() => {
    if (calls.length === 0) return;
    now = Date.now();
    const id = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(id);
  });

  let asking = $state<string | null>(null);
  let error = $state<string | null>(null);
  const stopButtons: Record<string, HTMLButtonElement | undefined> = {};

  async function stopCall(c: Card): Promise<void> {
    asking = null;
    const r = await app.stopCall(row.task, c.call_id);
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }

  async function resume(): Promise<void> {
    const r = await app.resumeTask(row.task);
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }
</script>

{#if sentence !== '' || calls.length > 0 || tabHidden}
  <div class="live-line" data-testid="live-line" data-kind={kind ?? 'unknown'}>
    {#if sentence !== ''}
      <p class="sm now" role="status">
        {#if working}
          <span class="spinner" data-testid="live-spinner" aria-hidden="true"></span>
        {:else if paused}
          <Glyph name="paused" size={16} />
        {:else if kind === 'waiting_approval'}
          <Glyph name="needs-approval" size={16} />
        {:else}
          <Glyph name="waiting" size={16} />
        {/if}
        <span class="words" data-testid="live-activity"><SafeText value={sentence} max={300} /></span>
      </p>
    {/if}

    {#if tabHidden}
      <p class="sm muted" role="status" data-testid="live-tab-hidden">{TAB_HIDDEN_WORDS}</p>
    {/if}

    {#each calls as c (c.id)}
      {@const fraction = c.progress ? progressFraction(c.progress) : null}
      <div class="call" data-testid="live-call" data-call={c.call_id}>
        <p class="sm summary"><SafeText value={say(c.summary)} max={200} oneLine /></p>
        <p class="xs muted times">
          {#if c.started_at != null}<span data-testid="live-elapsed">{tr('running for {time}', { time: duration(now - c.started_at) })}</span>{/if}
          {#if c.ends_at != null}
            <span data-testid="live-left"
              >{c.ends_at > now ? tr('Galamay stops waiting for it in {time}', { time: duration(c.ends_at - now) }) : tr('Galamay stops waiting for it now')}</span
            >
          {/if}
        </p>
        {#if c.progress}
          {#if fraction !== null}
            <div
              class="bar"
              role="progressbar"
              aria-label={tr('Progress of this call')}
              aria-valuemin="0"
              aria-valuemax={c.progress.total ?? 0}
              aria-valuenow={Math.min(c.progress.done, c.progress.total ?? 0)}
              data-testid="live-bar"
            >
              <div class="bar-fill" style:transform={`scaleX(${String(fraction)})`}></div>
            </div>
          {/if}
          <p class="xs progress" data-testid="live-progress">
            <span class="strong">{progressText(c.progress)}</span>
            {#if c.progress.message}
              {@const said = c.progress.message}
              <span class="muted"
                ><Tr text={'The server says: {words}'}>
                  {#snippet words()}<SafeText value={said} max={200} oneLine />{/snippet}
                </Tr></span
              >
            {/if}
          </p>
        {/if}
        {#if isServerTool(c.tool)}
          {#if asking === c.id}
            <Confirm
              question={tr('Stop this call?')}
              confirmLabel={tr('Stop call')}
              busy={app.busy.has(`stop-call:${row.task}:${c.call_id}`)}
              testid="call-stop-confirm"
              onconfirm={() => void stopCall(c)}
              oncancel={() => {
                asking = null;
                refocus(() => stopButtons[c.id]);
              }}
            >
              {tr('The tool server is told to cancel it. It may already have done part of the work, which Galamay cannot undo. The task goes on, and the AI reads that you stopped this call.')}
            </Confirm>
          {:else}
            <div>
              <button
                type="button"
                class="btn btn-outline"
                data-testid="call-stop"
                bind:this={stopButtons[c.id]}
                disabled={app.busy.has(`stop-call:${row.task}:${c.call_id}`)}
                onclick={() => (asking = c.id)}><Glyph name="stop" size={16} /> {tr('Stop this call')}</button
              >
            </div>
          {/if}
        {/if}
      </div>
    {/each}

    {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="live-error" />{/if}

    {#if paused && row.live}
      <div>
        <button type="button" class="btn btn-ink" data-testid="task-continue" disabled={app.busy.has(`resume:${row.task}`)} onclick={() => void resume()}
          >{tr('Continue')}</button
        >
      </div>
    {/if}
  </div>
{/if}

<style>
  .live-line {
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .now {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .now :global(svg) {
    margin-top: 1px;
    color: var(--gm-text-muted);
  }

  .words {
    min-width: 0;
  }

  /* An open ring that turns while Galamay works. With reduced motion it
     stands still: the sentence beside it already says what is happening. */
  .spinner {
    flex: none;
    width: var(--gm-icon-sm);
    height: var(--gm-icon-sm);
    margin-top: 1px;
    border: 2px solid var(--gm-text-muted);
    border-top-color: transparent;
    border-radius: 50%;
    animation: live-turn var(--gm-dur-wave) linear infinite;
  }

  @keyframes live-turn {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
    }
  }

  :global(:root:is([data-motion='still'], [data-motion='simple'])) .spinner {
    animation: none;
  }

  .call {
    display: grid;
    gap: var(--gm-space-2);
    padding-left: var(--gm-space-4);
    border-left: var(--gm-border-hair) solid var(--gm-line);
    min-width: 0;
  }

  .summary {
    min-width: 0;
  }

  .times,
  .progress {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--gm-space-4);
    min-width: 0;
  }

  .bar {
    height: 4px;
    max-width: 420px;
    background: var(--gm-sunk);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--gm-text-muted);
    transform-origin: left center;
    transition: transform 250ms linear;
  }

  :global(:root:is([data-motion='still'], [data-motion='simple'])) .bar-fill {
    transition: none;
  }

  @media (prefers-reduced-motion: reduce) {
    .bar-fill {
      transition: none;
    }
  }
</style>

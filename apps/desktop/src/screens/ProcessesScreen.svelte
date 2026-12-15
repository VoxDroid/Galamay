<script lang="ts">
  // The processes the AI started with commands: those running first, then
  // those that ended, then those of earlier runs of Galamay. One opens to
  // its output and its controls. Elapsed time ticks here, from what the
  // engine last said.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ProcessInfo } from '../lib/types.ts';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import ProcessOutput from './ProcessOutput.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import WatchList from '../lib/components/WatchList.svelte';
  import { allowedByText } from '../lib/modes.ts';
  import { duration, oneLine, when } from '../lib/text.ts';
  import { refocus } from '../lib/focus.ts';
  import { onMount } from 'svelte';

  let { app }: { app: AppState } = $props();

  let now = $state(Date.now());
  onMount(() => {
    app.invalidate('processes');
    const id = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(id);
  });

  /** When each version of a process's record arrived, to tick from. */
  const seenAt = new WeakMap<ProcessInfo, number>();
  function elapsed(p: ProcessInfo): number {
    if (!p.running || p.earlier) return p.running_ms;
    let at = seenAt.get(p);
    if (at === undefined) {
      at = Date.now();
      seenAt.set(p, at);
    }
    return p.running_ms + Math.max(0, now - at);
  }

  /** The time left before a running process is stopped, counted down from what the engine last said. */
  function limitLeft(p: ProcessInfo): number {
    return Math.max(0, (p.limit_left_ms ?? 0) - (elapsed(p) - p.running_ms));
  }

  const key = (p: ProcessInfo): string => `${p.task}:${String(p.step)}`;
  const current = $derived(app.processes.filter((p) => !p.earlier));
  const earlier = $derived(app.processes.filter((p) => p.earlier));
  let openKey = $state<string | null>(null);
  const open = $derived(app.processes.find((p) => key(p) === openKey) ?? null);
  let asking = $state(false);
  let limitMinutes = $state('');
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);

  // Who allowed it comes from the task's journal, loaded while it is open.
  $effect(() => {
    const p = open;
    if (!p) return;
    void app.openTask(p.task);
    return () => app.closeTask(p.task);
  });
  const allowedBy = $derived.by(() => {
    if (!open) return null;
    const step = app.journals[open.task]?.find((e) => e.step === open.step);
    return step ? allowedByText(step.allowed_by) : null;
  });

  function toggle(p: ProcessInfo): void {
    openKey = openKey === key(p) ? null : key(p);
    asking = false;
    error = null;
    note = null;
  }

  async function act(f: () => Promise<{ ok: boolean; error?: { message: string } }>, done: string): Promise<void> {
    const r = await f();
    if (r.ok) {
      error = null;
      note = done;
    } else {
      error = r.error?.message ?? 'That did not work.';
    }
  }

  async function stop(p: ProcessInfo): Promise<void> {
    asking = false;
    await act(() => app.stopProcess(p.id), 'Stopped.');
    refocus(() => document.querySelector<HTMLElement>('[data-testid="process-stop"]'));
  }

  async function setLimit(p: ProcessInfo): Promise<void> {
    const n = Number(limitMinutes);
    if (!Number.isFinite(n) || n <= 0) {
      error = 'Type a number of minutes, such as 30.';
      return;
    }
    await act(() => app.setProcessLimit(p.id, Math.round(n * 60)), `It is stopped ${String(n)} minutes after it started.`);
  }

  const busyFor = (p: ProcessInfo): boolean => app.busy.has(`process:${p.id}`);
</script>

<section aria-labelledby="processes-title" class="screen">
  <h1 id="processes-title" class="display d2">Processes</h1>
  <p class="lg explain">
    Programs the AI started with commands, in folders where you turned commands on. Stopping one here always works.
  </p>

  {#if app.processes.length === 0}
    <p class="muted" data-testid="processes-empty">
      No processes yet. When the AI runs a command in a folder where commands are on, it shows here with its output.
    </p>
  {:else}
    <ul class="list" data-testid="process-list">
      {#each current as p (key(p))}
        {@render row(p)}
      {/each}
    </ul>
    {#if earlier.length > 0}
      <h2 class="display d1">From earlier runs of Galamay</h2>
      <ul class="list" data-testid="earlier-list">
        {#each earlier as p (key(p))}
          {@render row(p)}
        {/each}
      </ul>
    {/if}
  {/if}

  <WatchList {app} />
</section>

{#snippet row(p: ProcessInfo)}
  <li class="card proc reach" data-testid="process-row" data-running={p.running} data-earlier={p.earlier} data-palette={p.running ? 'running' : p.exit_code === 0 ? 'done' : 'failed'}>
    <button type="button" class="row-btn" aria-expanded={openKey === key(p)} onclick={() => toggle(p)}>
      <code class="mono line"><SafeText value={oneLine(p.line)} max={160} /></code>
      <span class="sm meta">
        <span class="strong" data-testid="process-state"><SafeText value={p.state} max={200} /></span>
        {#if p.exit_code !== null}<span>exit code {p.exit_code}</span>{/if}
        <span class="faint">started {when(p.started_at / 1000)}</span>
        <span data-testid="process-elapsed">{p.running ? 'running for' : 'ran for'} {duration(elapsed(p))}</span>
        {#if p.background}<span class="faint">background</span>{/if}
        <ChatName chat={p.chat_label} tab={p.tab} id={p.chat} testid="process-chat" />
      </span>
    </button>
    {#if openKey === key(p)}
      <div class="detail" data-testid="process-detail">
        <dl class="facts sm">
          <div><dt class="muted">Command</dt><dd><code class="mono" data-testid="process-line"><SafeText value={p.line} max={9000} /></code></dd></div>
          <div><dt class="muted">Folder</dt><dd><PathText value={p.cwd} copy="Copy the path" /></dd></div>
          <div><dt class="muted">Chat</dt><dd><ChatName chat={p.chat_label} tab={p.tab} id={p.chat} max={120} testid="process-chat-full" /></dd></div>
          {#if p.id}<div><dt class="muted">Process</dt><dd>{p.id}</dd></div>{/if}
          {#if p.pid !== null}<div><dt class="muted">Windows process id</dt><dd data-testid="process-pid">{p.pid}</dd></div>{/if}
          {#if allowedBy}<div><dt class="muted">Allowed</dt><dd data-testid="process-allowed-by">{allowedBy}.</dd></div>{/if}
          {#if p.limit_left_ms !== null && p.running}<div><dt class="muted">Time limit</dt><dd data-testid="process-limit-left">stops in {duration(limitLeft(p))}</dd></div>{/if}
          {#if p.detached}<div><dt class="muted">When Galamay quits</dt><dd>It keeps running.</dd></div>{/if}
          {#if p.log_problem}<div><dt class="muted">Log</dt><dd><SafeText value={p.log_problem} max={300} /></dd></div>{/if}
        </dl>

        {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="process-error" />{/if}
        {#if note && !error}<Alert kind="done" text={note} ondismiss={() => (note = null)} testid="process-note" />{/if}

        {#if p.running && !p.earlier}
          {#if asking}
            <Confirm
              question="Stop this process?"
              confirmLabel="Stop process"
              busy={busyFor(p)}
              testid="process-stop-confirm"
              onconfirm={() => void stop(p)}
              oncancel={() => {
                asking = false;
                refocus(() => document.querySelector<HTMLElement>('[data-testid="process-stop"]'));
              }}
            >
              It and every program it started are stopped. What it already did cannot be undone by Galamay.
            </Confirm>
          {:else}
            <div class="actions">
              <button type="button" class="btn btn-outline" data-testid="process-stop" disabled={busyFor(p)} onclick={() => (asking = true)}>Stop</button>
              {#if !p.background}
                <button type="button" class="btn btn-outline" data-testid="process-more-time" disabled={busyFor(p)} onclick={() => void act(() => app.moreTime(p.id, 300), 'Galamay waits 5 more minutes for it.')}
                  >5 more minutes</button
                >
                <button type="button" class="btn btn-outline" data-testid="process-to-background" disabled={busyFor(p)} onclick={() => void act(() => app.toBackground(p.id), 'It runs in the background now.')}
                  >To background</button
                >
              {/if}
            </div>
            <form class="limit sm" novalidate onsubmit={(e) => { e.preventDefault(); void setLimit(p); }}>
              <label>Stop it <input type="number" min="1" step="1" inputmode="numeric" bind:value={limitMinutes} data-testid="process-limit" /> minutes after it started</label>
              <button type="submit" class="text-btn" disabled={busyFor(p)}>Set limit</button>
              {#if p.limit_left_ms !== null}
                <button type="button" class="text-btn" data-testid="process-limit-clear" disabled={busyFor(p)} onclick={() => void act(() => app.setProcessLimit(p.id, null), 'No time limit now.')}>Clear limit</button>
              {/if}
            </form>
          {/if}
        {/if}

        {#if p.log}
          <div>
            <button type="button" class="text-btn sm" data-testid="process-open-log" onclick={() => void act(() => app.openProcessLog(p), 'The log opened in another window.')}>Open log</button>
          </div>
        {/if}
        {#if p.id && !p.earlier}
          <ProcessOutput {app} process={p} />
        {/if}
      </div>
    {/if}
  </li>
{/snippet}

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .explain {
    max-width: 660px;
  }

  .list {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .proc {
    display: grid;
    gap: var(--gm-space-3);
  }

  .row-btn {
    display: grid;
    gap: var(--gm-space-1);
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .line {
    overflow-wrap: anywhere;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }

  .detail {
    display: grid;
    gap: var(--gm-space-4);
  }

  .facts {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
  }

  .facts > div {
    display: grid;
    grid-template-columns: 11rem 1fr;
    gap: var(--gm-space-3);
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .actions,
  .limit {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .limit input {
    width: 6rem;
  }
</style>

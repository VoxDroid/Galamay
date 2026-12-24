<script lang="ts">
  // The processes the AI started with commands: those running first, then
  // those that ended, then those of earlier runs of Galamay. One opens to
  // its output and its controls. Elapsed time ticks here, from what the
  // engine last said.
  import type { AppState, Result } from '../lib/state.svelte.ts';
  import type { ProcessInfo } from '../lib/types.ts';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import ProcessOutput from './ProcessOutput.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import WatchList from '../lib/components/WatchList.svelte';
  import { allowedByText } from '../lib/modes.ts';
  import { duration, oneLine, portsText, when } from '../lib/text.ts';
  import { refocus } from '../lib/focus.ts';
  import { onMount } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  /** How often the list is read again while a process runs, to show its ports. */
  const PORTS_REFRESH_MS = 5000;

  let now = $state(Date.now());
  onMount(() => {
    app.invalidate('processes');
    const id = setInterval(() => (now = Date.now()), 1000);
    // The ports a process listens on are read when the list is, so a running one is read again now and then.
    const ports = setInterval(() => {
      if (app.processes.some((p) => p.running && !p.earlier)) app.invalidate('processes');
    }, PORTS_REFRESH_MS);
    return () => {
      clearInterval(id);
      clearInterval(ports);
    };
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
  function limitLeft(p: ProcessInfo, left: number): number {
    return Math.max(0, left - (elapsed(p) - p.running_ms));
  }

  const key = (p: ProcessInfo): string => `${p.task}:${String(p.step)}`;
  const current = $derived(app.processes.filter((p) => !p.earlier));
  const earlier = $derived(app.processes.filter((p) => p.earlier));
  let openKey = $state<string | null>(null);
  const open = $derived(app.processes.find((p) => key(p) === openKey) ?? null);
  let asking = $state(false);
  let askingRestart = $state(false);
  let limitMinutes = $state('');
  let telling = $state(false);
  let tellNote = $state('');
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);

  // Who allowed it comes from the task's journal, loaded while it is open.
  $effect(() => {
    const p = open;
    if (!p) return;
    void app.openTask(p.task);
    return () => app.closeTask(p.task);
  });
  function allowedBy(p: ProcessInfo): string | null {
    const step = app.journals[p.task]?.find((e) => e.step === p.step);
    return step ? allowedByText(step.allowed_by) : null;
  }

  function toggle(p: ProcessInfo): void {
    openKey = openKey === key(p) ? null : key(p);
    asking = false;
    askingRestart = false;
    telling = false;
    tellNote = '';
    limitMinutes = '';
    error = null;
    note = null;
  }

  /** Whether it worked, and it is still the process that is open. */
  async function act(p: ProcessInfo, f: () => Promise<Result>, done: string): Promise<boolean> {
    const r = await f();
    // The answer is about this process, not about the one opened meanwhile.
    if (openKey !== key(p)) return false;
    if (r.ok) {
      error = null;
      note = done;
    } else {
      // A failure without words is still said.
      error = r.error.message || tr('That did not work.');
    }
    return r.ok;
  }

  async function stop(p: ProcessInfo): Promise<void> {
    asking = false;
    const here = await act(p, () => app.stopProcess(p.id), tr('Stopped.'));
    if (here) refocus(() => document.querySelector<HTMLElement>('[data-testid="process-stop"]'));
  }

  async function restart(p: ProcessInfo): Promise<void> {
    askingRestart = false;
    await act(p, () => app.restartProcess(p.id), tr('Started again.'));
    // A new command is a new step of the journal, so the row's key changes: keep it open.
    const again = app.processes.find((x) => x.id === p.id);
    if (again && openKey === key(p)) openKey = key(again);
    refocus(() => document.querySelector<HTMLElement>('[data-testid="process-restart"]'));
  }

  async function setLimit(p: ProcessInfo): Promise<void> {
    const n = Number(limitMinutes);
    if (!Number.isFinite(n) || n <= 0) {
      error = tr('Type a number of minutes, such as 30.');
      return;
    }
    await act(p, () => app.setProcessLimit(p.id, Math.round(n * 60)), trn(n, 'It is stopped {n} minute after it started.', 'It is stopped {n} minutes after it started.', { n: String(n) }));
  }

  async function tell(p: ProcessInfo): Promise<void> {
    // What the user wrote stays when it was not sent.
    if (!(await act(p, () => app.tellAboutProcess(p.id, tellNote), tr('Sent to the chat.')))) return;
    telling = false;
    tellNote = '';
    refocus(() => document.querySelector<HTMLElement>('[data-testid="process-tell"]'));
  }

  const busyFor = (p: ProcessInfo): boolean => app.busy.has(`process:${p.id}`);
</script>

<section aria-labelledby="processes-title" class="screen">
  <h1 id="processes-title" class="display d2">{tr('Processes')}</h1>
  <p class="lg explain">
    {tr('Programs the AI started with commands, in folders where you turned commands on. Stopping one here always works.')}
  </p>

  {#if app.processes.length === 0}
    <p class="muted" data-testid="processes-empty">
      {tr('No processes yet. When the AI runs a command in a folder where commands are on, it shows here with its output.')}
    </p>
  {:else}
    <ul class="list" data-testid="process-list">
      {#each current as p (key(p))}
        {@render row(p)}
      {/each}
    </ul>
    {#if earlier.length > 0}
      <h2 class="display d1">{tr('From earlier runs of Galamay')}</h2>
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
        <span class="strong" data-testid="process-state"><SafeText value={say(p.state)} max={200} /></span>
        {#if p.exit_code !== null}<span>{tr('exit code {exit_code}', { exit_code: String(p.exit_code) })}</span>{/if}
        <span class="faint">{tr('started {time}', { time: when(p.started_at / 1000) })}</span>
        <span data-testid="process-elapsed">{p.running ? tr('running for {time}', { time: duration(elapsed(p)) }) : tr('ran for {time}', { time: duration(elapsed(p)) })}</span>
        {#if p.background}<span class="faint">{tr('background')}</span>{/if}
        {#if p.ports?.length}<span data-testid="process-ports">{portsText(p.ports)}</span>{/if}
        <ChatName chat={p.chat_label} tab={p.tab} id={p.chat} testid="process-chat" />
      </span>
    </button>
    {#if openKey === key(p)}
      {@const allowed = allowedBy(p)}
      <div class="detail" data-testid="process-detail">
        <dl class="facts sm">
          <div><dt class="muted">{tr('Command')}</dt><dd><code class="mono" data-testid="process-line"><SafeText value={p.line} max={9000} /></code></dd></div>
          <div><dt class="muted">{tr('Folder')}</dt><dd><PathText value={p.cwd} copy={tr('Copy the path')} /></dd></div>
          <div><dt class="muted">{tr('Chat')}</dt><dd><ChatName chat={p.chat_label} tab={p.tab} id={p.chat} max={120} testid="process-chat-full" /></dd></div>
          {#if p.id}<div><dt class="muted">{tr('Process')}</dt><dd>{p.id}</dd></div>{/if}
          {#if p.pid !== null}<div><dt class="muted">{tr('Process id')}</dt><dd data-testid="process-pid">{p.pid}</dd></div>{/if}
          {#if p.ports?.length}
            <div>
              <dt class="muted">{tr('Listens on')}</dt>
              <dd data-testid="process-ports-detail">
                {#each p.ports as x, i (i)}<span class="block"><Tr text={'{port} on {address}, {name} (process id {pid})'} vars={{ port: String(x.port), address: x.address, pid: String(x.pid) }}>{#snippet name()}<SafeText value={x.name} max={80} />{/snippet}</Tr></span>{/each}
              </dd>
            </div>
          {/if}
          {#if p.restarts}<div><dt class="muted">{tr('Restarted')}</dt><dd data-testid="process-restarts">{p.restarts === 1 ? tr('Once') : trn(p.restarts, '{n} times', '{n} times')}</dd></div>{/if}
          {#if allowed}<div><dt class="muted">{tr('Allowed')}</dt><dd data-testid="process-allowed-by">{`${allowed}.`}</dd></div>{/if}
          {#if p.limit_left_ms !== null && p.running}<div><dt class="muted">{tr('Time limit')}</dt><dd data-testid="process-limit-left">{tr('stops in {time}', { time: duration(limitLeft(p, p.limit_left_ms)) })}</dd></div>{/if}
          {#if p.detached}<div><dt class="muted">{tr('When Galamay quits')}</dt><dd>{tr('It keeps running.')}</dd></div>{/if}
          {#if p.log_problem}<div><dt class="muted">{tr('Log')}</dt><dd><SafeText value={say(p.log_problem)} max={300} /></dd></div>{/if}
        </dl>

        {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="process-error" />{/if}
        {#if note && !error}<Alert kind="done" text={say(note)} ondismiss={() => (note = null)} testid="process-note" />{/if}

        {#if !p.earlier && p.tab !== null && p.tab >= 0}
          {#if telling}
            <form class="tell sm" novalidate data-testid="process-tell-form" onsubmit={(e) => { e.preventDefault(); void tell(p); }}>
              <label for="tell-note">{tr('Message to the AI')}</label>
              <textarea id="tell-note" rows="3" maxlength="2000" bind:value={tellNote} data-testid="process-tell-note"></textarea>
              <p class="faint">{tr('Sent in its chat as your message. Leave it empty to ask the AI to look at this process.')}</p>
              <div class="actions">
                <button type="submit" class="btn btn-ink" data-testid="process-tell-send" disabled={busyFor(p)}>{tr('Send')}</button>
                <button
                  type="button"
                  class="btn btn-outline"
                  onclick={() => {
                    telling = false;
                    refocus(() => document.querySelector<HTMLElement>('[data-testid="process-tell"]'));
                  }}>{tr('Cancel')}</button
                >
              </div>
            </form>
          {:else}
            <div class="actions">
              <button type="button" class="btn btn-outline" data-testid="process-tell" disabled={busyFor(p)} onclick={() => { telling = true; refocus(() => document.getElementById('tell-note')); }}>{tr('Tell the AI')}</button>
            </div>
          {/if}
        {/if}

        {#if p.running && !p.earlier}
          {#if asking}
            <Confirm
              question={tr('Stop this process?')}
              confirmLabel={tr('Stop process')}
              busy={busyFor(p)}
              testid="process-stop-confirm"
              onconfirm={() => void stop(p)}
              oncancel={() => {
                asking = false;
                refocus(() => document.querySelector<HTMLElement>('[data-testid="process-stop"]'));
              }}
            >
              {tr('It and every program it started are stopped. What it already did cannot be undone by Galamay.')}
            </Confirm>
          {:else}
            <div class="actions">
              <button type="button" class="btn btn-outline" data-testid="process-stop" disabled={busyFor(p)} onclick={() => (asking = true)}>{tr('Stop')}</button>
              {#if !p.background}
                <button type="button" class="btn btn-outline" data-testid="process-more-time" disabled={busyFor(p)} onclick={() => void act(p, () => app.moreTime(p.id, 300), tr('Galamay waits 5 more minutes for it.'))}
                  >{tr('5 more minutes')}</button
                >
                <button type="button" class="btn btn-outline" data-testid="process-to-background" disabled={busyFor(p)} onclick={() => void act(p, () => app.toBackground(p.id), tr('It runs in the background now.'))}
                  >{tr('To background')}</button
                >
              {/if}
            </div>
            <form class="limit sm" novalidate onsubmit={(e) => { e.preventDefault(); void setLimit(p); }}>
              <label><Tr text={'Stop it {field} minutes after it started'}>{#snippet field()}<input type="number" min="1" step="1" inputmode="numeric" bind:value={limitMinutes} data-testid="process-limit" />{/snippet}</Tr></label>
              <button type="submit" class="text-btn" disabled={busyFor(p)}>{tr('Set limit')}</button>
              {#if p.limit_left_ms !== null}
                <button type="button" class="text-btn" data-testid="process-limit-clear" disabled={busyFor(p)} onclick={() => void act(p, () => app.setProcessLimit(p.id, null), tr('No time limit now.'))}>{tr('Clear limit')}</button>
              {/if}
            </form>
          {/if}
        {/if}

        {#if p.can_restart && !p.earlier && p.id}
          {#if askingRestart}
            <Confirm
              question={tr('Restart this process?')}
              confirmLabel={tr('Restart process')}
              busy={busyFor(p)}
              testid="process-restart-confirm"
              onconfirm={() => void restart(p)}
              oncancel={() => {
                askingRestart = false;
                refocus(() => document.querySelector<HTMLElement>('[data-testid="process-restart"]'));
              }}
            >
              {p.running
                ? tr('It and every program it started are stopped, then the same program starts again with the same arguments and folder. Its output goes on in the same log. What it already did cannot be undone by Galamay.')
                : tr('The same program starts again with the same arguments and folder. Its output goes on in the same log. What it already did cannot be undone by Galamay.')}
            </Confirm>
          {:else}
            <div class="actions">
              <button type="button" class="btn btn-outline" data-testid="process-restart" disabled={busyFor(p)} onclick={() => (askingRestart = true)}>{tr('Restart')}</button>
            </div>
          {/if}
        {/if}

        {#if p.log}
          <div>
            <button type="button" class="text-btn sm" data-testid="process-open-log" onclick={() => void act(p, () => app.openProcessLog(p), tr('The log opened in another window.'))}>{tr('Open log')}</button>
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
    max-width: 760px;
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

  .block {
    display: block;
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

  .tell {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
  }

  .tell p {
    margin: 0;
  }
</style>

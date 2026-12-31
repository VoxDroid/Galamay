<script lang="ts">
  // The programs the AI started with commands, one line each: those running
  // first, then those that ended, then those of earlier runs of Galamay. A
  // row has its own Stop and its ports, and opens to the output and what can
  // be done with it. Elapsed time ticks here, from what the engine last said.
  // Watched files and scheduled messages follow.
  import type { AppState, Result } from '../lib/state.svelte.ts';
  import type { ProcessInfo } from '../lib/types.ts';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import ProcessOutput from './ProcessOutput.svelte';
  import SchedulesScreen from './SchedulesScreen.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import WatchList from '../lib/components/WatchList.svelte';
  import { allowedByText } from '../lib/modes.ts';
  import { duration, oneLine, visibleProse, when } from '../lib/text.ts';
  import { endedAs, folderName, portNumbers, shortCommand } from '../lib/running.ts';
  import { refocus } from '../lib/focus.ts';
  import { onMount, untrack } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  /** How often the list is read again while a process runs, to show its ports. */
  const PORTS_REFRESH_MS = 5000;
  /** A command or a folder name is cut by the row's width, not by a button of its own. */
  const UNCUT = 20000;

  let now = $state(Date.now());
  onMount(() => {
    app.invalidate('processes');
    const id = setInterval(() => (now = Date.now()), 1000);
    // The ports a process listens on are read when the list is, so a running one is read again now and then.
    const ports = setInterval(() => {
      if (app.runningProcesses.length > 0) app.invalidate('processes');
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

  // A restart is a new step of the journal and the same program: its id keeps its row.
  const key = (p: ProcessInfo): string => p.id || `${p.task}:${String(p.step)}`;
  const current = $derived(app.processes.filter((p) => !p.earlier));
  const earlier = $derived(app.processes.filter((p) => p.earlier));
  /** The chat is named only when it tells one program from another. */
  const chats = $derived(new Set(current.map((p) => p.chat || String(p.tab))).size > 1);
  let openKey = $state<string | null>(null);
  const open = $derived(app.processes.find((p) => key(p) === openKey) ?? null);
  let limitMinutes = $state('');
  let tellNote = $state('');
  /** What the last action on a row came to. */
  let said = $state<{ key: string; ok: boolean; text: string } | null>(null);
  const rows: Record<string, HTMLLIElement | undefined> = {};
  const rowPart = (k: string, selector: string): HTMLElement | null | undefined => rows[k]?.querySelector<HTMLElement>(selector);

  // Who allowed it comes from the task's journal, loaded while it is open.
  const openTask = $derived(open?.task ?? null);
  $effect(() => {
    const task = openTask;
    if (task === null) return;
    void app.openTask(task);
    return () => app.closeTask(task);
  });
  function allowedBy(p: ProcessInfo): string | null {
    const step = app.journals[p.task]?.find((e) => e.step === p.step);
    return step ? allowedByText(step.allowed_by) : null;
  }

  function show(k: string | null): void {
    openKey = k;
    tellNote = '';
    limitMinutes = '';
    said = null;
  }

  // Another page names the program whose row is shown opened.
  $effect(() => {
    const id = app.openedProcess;
    if (id === null) return;
    untrack(() => {
      app.openedProcess = null;
      const p = current.find((x) => x.id === id);
      if (!p) return;
      show(key(p));
      refocus(() => {
        const button = rowPart(key(p), '.row-btn');
        button?.scrollIntoView({ block: 'nearest' });
        return button;
      });
    });
  });

  function failed(k: string, r: Result): void {
    // A failure without words is still said.
    if (!r.ok) said = { key: k, ok: false, text: r.error.message || tr('That did not work.') };
  }

  /** An action of the opened row. Whether it worked, and it is still the process that is open. */
  async function act(p: ProcessInfo, f: () => Promise<Result>, done: string): Promise<boolean> {
    const r = await f();
    // The answer is about this process, not about the one opened meanwhile.
    if (openKey !== key(p)) return false;
    if (r.ok) said = { key: key(p), ok: true, text: done };
    else failed(key(p), r);
    return r.ok;
  }

  async function stop(p: ProcessInfo): Promise<void> {
    said = null;
    failed(key(p), await app.stopProcess(p.id));
    // The button goes with the program: the row keeps the focus.
    refocus(() => rowPart(key(p), '[data-testid="process-stop"]') ?? rowPart(key(p), '.row-btn'));
  }

  async function openPort(p: ProcessInfo, port: number): Promise<void> {
    said = null;
    failed(key(p), await app.openPort(port));
  }

  async function restart(p: ProcessInfo): Promise<void> {
    await act(p, () => app.restartProcess(p.id), tr('Started again.'));
    refocus(() => rowPart(key(p), '[data-testid="process-restart"]'));
  }

  async function setLimit(p: ProcessInfo): Promise<void> {
    const n = Number(limitMinutes);
    if (!Number.isFinite(n) || n <= 0) {
      said = { key: key(p), ok: false, text: tr('Type a number of minutes, such as 30.') };
      return;
    }
    await act(p, () => app.setProcessLimit(p.id, Math.round(n * 60)), trn(n, 'It is stopped {n} minute after it started.', 'It is stopped {n} minutes after it started.', { n: String(n) }));
  }

  async function tell(p: ProcessInfo): Promise<void> {
    // What the user wrote stays when it was not sent.
    if (await act(p, () => app.tellAboutProcess(p.id, tellNote), tr('Sent to the chat.'))) tellNote = '';
  }

  const busyFor = (p: ProcessInfo): boolean => app.busy.has(`process:${p.id}`);
  /** Whether its chat can be written to. */
  const canTell = (p: ProcessInfo): boolean => !p.earlier && p.tab !== null && p.tab >= 0;
</script>

<section aria-labelledby="processes-title" class="screen">
  <h1 id="processes-title" class="display d2">{tr('Running')}</h1>

  {#if app.runningProcesses.length === 0}
    <p class="muted" data-testid="processes-empty">{tr('Nothing is running.')}</p>
  {/if}
  {#if current.length > 0}
    <ul class="list" data-testid="process-list">
      {#each current as p (key(p))}
        {@render row(p)}
      {/each}
    </ul>
  {/if}
  {#if earlier.length > 0}
    <h2 class="display d1">{tr('From earlier runs of Galamay')}</h2>
    <ul class="list" data-testid="earlier-list">
      {#each earlier as p (key(p))}
        {@render row(p)}
      {/each}
    </ul>
  {/if}

  <WatchList {app} />
  <SchedulesScreen {app} inline />
</section>

{#snippet row(p: ProcessInfo)}
  {@const running = p.running && !p.earlier}
  {@const ended = endedAs(p)}
  {@const command = shortCommand(p)}
  <li
    class="card proc reach"
    data-testid="process-row"
    data-running={p.running}
    data-earlier={p.earlier}
    data-palette={running ? 'running' : ended === 'ok' ? 'done' : ended === 'failed' ? 'failed' : 'waiting'}
    bind:this={rows[key(p)]}
  >
    <div class="head">
      <button type="button" class="row-btn" aria-expanded={openKey === key(p)} onclick={() => show(openKey === key(p) ? null : key(p))}>
        <code class="mono command" data-testid="process-command"><SafeText value={command} max={UNCUT} oneLine /></code>
        <span class="sm muted meta">
          <span class="folder" data-testid="process-folder"><SafeText value={folderName(p.cwd)} max={UNCUT} oneLine /></span>
          {#if running}
            <span data-testid="process-elapsed">{tr('running for {time}', { time: duration(elapsed(p)) })}</span>
          {:else}
            <span class="state" class:failed={ended === 'failed'} data-testid="process-state">
              {#if ended === 'failed'}<Glyph name="failed" size={16} />{/if}
              <SafeText value={say(p.state)} max={200} oneLine />
            </span>
            <span data-testid="process-elapsed">{p.earlier ? tr('started {time}', { time: when(p.started_at / 1000) }) : tr('ran for {time}', { time: duration(elapsed(p)) })}</span>
          {/if}
          {#if chats && !p.earlier}<ChatName chat={p.chat_label} tab={p.tab} id={p.chat} testid="process-chat" />{/if}
        </span>
      </button>
      {#if running}
        <span class="ends">
          {#each portNumbers(p) as port (port)}
            <button type="button" class="text-btn sm port" data-testid="process-port" title={tr('Open in your browser')} onclick={() => void openPort(p, port)}>{`localhost:${String(port)}`}</button>
          {/each}
          {#if p.id}
            <button
              type="button"
              class="btn btn-outline"
              data-testid="process-stop"
              aria-label={tr('Stop {command}', { command: oneLine(visibleProse(command)) })}
              disabled={busyFor(p)}
              onclick={() => void stop(p)}>{tr('Stop')}</button
            >
          {/if}
        </span>
      {/if}
    </div>

    {#if said?.key === key(p)}
      <Alert kind={said.ok ? 'done' : 'failed'} text={say(said.text)} ondismiss={() => (said = null)} testid={said.ok ? 'process-note' : 'process-error'} />
    {/if}

    {#if openKey === key(p)}
      <div class="detail" data-testid="process-detail">
        {#if p.log_problem}<p class="sm muted" data-testid="process-log-problem"><SafeText value={say(p.log_problem)} max={300} /></p>{/if}
        {#if p.id && !p.earlier}
          <ProcessOutput {app} process={p}>
            {#snippet actions()}{@render buttons(p)}{/snippet}
          </ProcessOutput>
        {:else}
          <div class="actions">{@render buttons(p)}</div>
        {/if}
        {@render details(p)}
      </div>
    {/if}
  </li>
{/snippet}

{#snippet buttons(p: ProcessInfo)}
  {#if p.can_restart && !p.earlier && p.id}
    <button type="button" class="btn btn-outline" data-testid="process-restart" disabled={busyFor(p)} onclick={() => void restart(p)}>{tr('Restart')}</button>
  {/if}
  {#if canTell(p)}
    <button type="button" class="btn btn-outline" data-testid="process-ask" disabled={busyFor(p)} onclick={() => void act(p, () => app.tellAboutProcess(p.id, ''), tr('Sent to the chat.'))}
      >{tr('Ask the AI to look')}</button
    >
  {/if}
  {#if p.running && !p.earlier && !p.background}
    <button type="button" class="btn btn-outline" data-testid="process-more-time" disabled={busyFor(p)} onclick={() => void act(p, () => app.moreTime(p.id, 300), tr('Galamay waits 5 more minutes for it.'))}
      >{tr('5 more minutes')}</button
    >
    <button type="button" class="btn btn-outline" data-testid="process-to-background" disabled={busyFor(p)} onclick={() => void act(p, () => app.toBackground(p.id), tr('It runs in the background now.'))}
      >{tr('To background')}</button
    >
  {/if}
  {#if p.log}
    <button type="button" class="text-btn sm" data-testid="process-open-log" onclick={() => void act(p, () => app.openProcessLog(p), tr('The log opened in another window.'))}>{tr('Open log')}</button>
  {/if}
{/snippet}

{#snippet details(p: ProcessInfo)}
  {@const allowed = allowedBy(p)}
  <details class="more" data-testid="process-more">
    <summary class="text-btn sm">{tr('Details')}</summary>
    <div class="inside">
      <dl class="facts sm">
        <div><dt class="muted">{tr('Command')}</dt><dd><code class="mono" data-testid="process-line"><SafeText value={p.line} max={9000} /></code></dd></div>
        {#if p.program}<div><dt class="muted">{tr('Program')}</dt><dd data-testid="process-program"><PathText value={p.program} /></dd></div>{/if}
        <div><dt class="muted">{tr('Folder')}</dt><dd><PathText value={p.cwd} copy={tr('Copy the path')} /></dd></div>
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
        {#if allowed}<div><dt class="muted">{tr('Allowed')}</dt><dd data-testid="process-allowed-by">{`${allowed}.`}</dd></div>{/if}
        {#if p.limit_left_ms !== null && p.running}<div><dt class="muted">{tr('Time limit')}</dt><dd data-testid="process-limit-left">{tr('stops in {time}', { time: duration(limitLeft(p, p.limit_left_ms)) })}</dd></div>{/if}
        {#if p.detached}<div><dt class="muted">{tr('When Galamay quits')}</dt><dd>{tr('It keeps running.')}</dd></div>{/if}
      </dl>

      {#if p.running && !p.earlier}
        <form class="limit sm" novalidate onsubmit={(e) => { e.preventDefault(); void setLimit(p); }}>
          <label><Tr text={'Stop it {field} minutes after it started'}>{#snippet field()}<input type="number" min="1" step="1" inputmode="numeric" bind:value={limitMinutes} data-testid="process-limit" />{/snippet}</Tr></label>
          <button type="submit" class="text-btn" disabled={busyFor(p)}>{tr('Set limit')}</button>
          {#if p.limit_left_ms !== null}
            <button type="button" class="text-btn" data-testid="process-limit-clear" disabled={busyFor(p)} onclick={() => void act(p, () => app.setProcessLimit(p.id, null), tr('No time limit now.'))}>{tr('Clear limit')}</button>
          {/if}
        </form>
      {/if}

      {#if canTell(p)}
        <form class="tell sm" novalidate data-testid="process-tell-form" onsubmit={(e) => { e.preventDefault(); void tell(p); }}>
          <label for="tell-note">{tr('Tell the AI something else')}</label>
          <textarea id="tell-note" rows="2" maxlength="2000" bind:value={tellNote} data-testid="process-tell-note"></textarea>
          <div><button type="submit" class="btn btn-outline" data-testid="process-tell-send" disabled={busyFor(p) || tellNote.trim() === ''}>{tr('Send')}</button></div>
        </form>
      {/if}
    </div>
  </details>
{/snippet}

<style>
  .screen {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-5);
  }

  .list {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .proc {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-3);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-2) var(--gm-space-4);
  }

  .row-btn {
    flex: 1 1 16rem;
    min-width: 0;
    min-height: var(--gm-hit-min);
    display: flex;
    flex-wrap: wrap;
    align-content: center;
    align-items: baseline;
    gap: 0 var(--gm-space-4);
    padding: 0;
    border: 0;
    border-radius: var(--gm-radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .command {
    min-width: 0;
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .row-btn:hover .command {
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--gm-space-3);
    min-width: 0;
  }

  .folder {
    max-width: 16rem;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .state {
    display: inline-flex;
    align-items: baseline;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .state :global(svg) {
    align-self: center;
  }

  /* The house's failure is ink and its blot, in words: it stands out of the quiet line. */
  .state.failed {
    color: var(--gm-status-failed-mark);
    font-weight: var(--gm-weight-strong);
  }

  /* The ports and Stop stay together at the right, on a line of their own when the row is narrow. */
  .ends {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: center;
    gap: var(--gm-space-2) var(--gm-space-4);
    margin-left: auto;
  }

  .port {
    font-family: var(--gm-font-mono);
    font-weight: var(--gm-weight-regular);
  }

  .detail {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-3);
  }

  .more summary {
    list-style: none;
    width: fit-content;
  }

  .more summary::-webkit-details-marker {
    display: none;
  }

  .more summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .inside {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding-top: var(--gm-space-2);
  }

  .facts {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
  }

  .facts > div {
    display: grid;
    grid-template-columns: minmax(6rem, 11rem) minmax(0, 1fr);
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
</style>

<script lang="ts">
  // The window: a masthead with the connection line, a row of sections, and
  // one page at a time on the paper. A band under the sections says when a
  // request waits for an answer, wherever the user is.
  import type { AppState, Screen } from './lib/state.svelte.ts';
  import Glyph from './lib/components/Glyph.svelte';
  import Mark from './lib/components/Mark.svelte';
  import { plural } from './lib/text.ts';
  import StatusScreen from './screens/StatusScreen.svelte';
  import PairingScreen from './screens/PairingScreen.svelte';
  import FoldersScreen from './screens/FoldersScreen.svelte';
  import ApprovalsScreen from './screens/ApprovalsScreen.svelte';
  import HistoryScreen from './screens/HistoryScreen.svelte';
  import SettingsScreen from './screens/SettingsScreen.svelte';
  import ProcessesScreen from './screens/ProcessesScreen.svelte';
  import ServersScreen from './screens/ServersScreen.svelte';
  import SkillsScreen from './screens/SkillsScreen.svelte';
  import SitesScreen from './screens/SitesScreen.svelte';
  import AboutScreen from './screens/AboutScreen.svelte';
  import HelpScreen from './screens/HelpScreen.svelte';
  import QuitNotice from './screens/QuitNotice.svelte';
  import StartFailure from './screens/StartFailure.svelte';
  import CloseNotice from './screens/CloseNotice.svelte';
  import { refocus } from './lib/focus.ts';

  let { app }: { app: AppState } = $props();

  // In the order shown; `key` is the number that opens it with Ctrl. The
  // first six keep the numbers they had before Processes came.
  const SECTIONS: { id: Screen; label: string; key: number | null }[] = [
    { id: 'status', label: 'Status', key: 1 },
    { id: 'pairing', label: 'Pairing', key: 2 },
    { id: 'folders', label: 'Folders', key: 3 },
    { id: 'approvals', label: 'Approvals', key: 4 },
    { id: 'history', label: 'History', key: 5 },
    { id: 'processes', label: 'Processes', key: 7 },
    { id: 'servers', label: 'Tool servers', key: null },
    { id: 'skills', label: 'Skills', key: null },
    { id: 'sites', label: 'Sites', key: null },
    { id: 'settings', label: 'Settings', key: 6 },
    { id: 'help', label: 'Help', key: 8 },
    { id: 'about', label: 'About', key: 9 },
  ];

  let page = $state<HTMLElement | null>(null);

  function go(s: Screen): void {
    app.screen = s;
    app.withdrawn = null;
    page?.scrollTo({ top: 0 });
  }

  // Ctrl+1 to Ctrl+9 open the sections by their numbers; the focus goes to
  // the section's heading, so the next Tab starts at the top of its page.
  function onkeydown(e: KeyboardEvent): void {
    if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
    if (!app.ready || app.engine.state === 'failed' || app.closeAsked || app.quitAsked) return;
    const n = /^[1-9]$/.test(e.key) ? Number(e.key) : 0;
    const section = SECTIONS.find((s) => s.key === n);
    if (!section) return;
    e.preventDefault();
    go(section.id);
    refocus(() => {
      const h = page?.querySelector('h1');
      h?.setAttribute('tabindex', '-1');
      return h;
    });
  }

  const waiting = $derived(app.waitingCount + app.pendingPlans.length);
  const runningCount = $derived(app.runningProcesses.length);
</script>

<svelte:window {onkeydown} />

{#if !app.ready && app.loadError === null}
  <div class="boot" aria-busy="true">
    <Mark size={48} />
  </div>
{:else if !app.ready}
  <div class="boot-error">
    <Mark size={48} />
    <h1 class="display d3">Galamay could not show its window.</h1>
    <p class="lg">{app.loadError}</p>
    <div>
      <button type="button" class="btn btn-ink" onclick={() => void app.start()}>Try again</button>
    </div>
  </div>
{:else if app.engine.state === 'failed'}
  <StartFailure {app} />
{:else}
  <div class="shell">
    <header class="masthead">
      <div class="brand">
        <Mark size={32} />
        <span class="display d1 wordmark">Galamay</span>
      </div>
      <div class="link" data-testid="connection">
        {#if app.engine.state === 'starting'}
          <span class="muted">Starting</span>
        {:else if app.engine.state === 'stopped'}
          <span class="muted">Quitting</span>
        {:else if app.status?.connected}
          <span class="on"><Glyph name="connected" size={16} /> Connected</span>
          <span class="faint sm">port {app.status.port}</span>
        {:else}
          <span class="off"><Glyph name="disconnected" size={16} /> Not connected</span>
          {#if app.status}<span class="faint sm">port {app.status.port}</span>{/if}
        {/if}
      </div>
    </header>

    <nav class="tabs" aria-label="Sections">
      {#each SECTIONS as s (s.id)}
        <button
          type="button"
          class="tab"
          aria-current={app.screen === s.id ? 'page' : undefined}
          data-testid={`tab-${s.id}`}
          onclick={() => go(s.id)}
        >
          {s.label}
          {#if s.id === 'approvals' && waiting > 0}
            <span class="count" data-palette="approval" aria-label={plural(waiting, 'waiting', 'waiting')}>{waiting}</span>
          {/if}
          {#if s.id === 'processes' && runningCount > 0}
            <span class="count" data-palette="running" data-testid="processes-count" aria-label={plural(runningCount, 'running', 'running')}>{runningCount}</span>
          {/if}
        </button>
      {/each}
    </nav>

    {#if waiting > 0 && app.screen !== 'approvals'}
      <div class="band raised reach" role="status" data-palette="approval" data-testid="approval-band">
        <Glyph name="needs-approval" size={20} />
        <p>
          <span class="strong">{waiting === 1 ? 'A request needs your answer.' : `${String(waiting)} requests need your answer.`}</span>
          <span class="muted">Nothing changes until you answer.</span>
        </p>
        <button type="button" class="btn btn-ink" onclick={() => go('approvals')}>Review</button>
      </div>
    {/if}

    {#if app.mode === 'bypass'}
      <div class="band raised reach" role="status" data-palette="running" data-testid="bypass-band">
        <Glyph name="running" size={20} />
        <p>
          <span class="strong">Bypass is on: every change runs without asking.</span>
          <span class="muted">It lasts until Galamay quits. File changes can still be undone; commands cannot.</span>
        </p>
        <button type="button" class="btn btn-ink" data-testid="bypass-off" disabled={app.busy.has('mode')} onclick={() => void app.setMode('manual')}
          >Back to Manual</button
        >
      </div>
    {:else if app.bypassEnded}
      <div class="band raised reach" role="status" data-palette="paused" data-testid="bypass-ended">
        <Glyph name="paused" size={20} />
        <p>
          <span class="strong">The approval mode is back to Manual.</span>
          <span class="muted">Bypass was on when Galamay last quit, and it lasts only until then.</span>
        </p>
        <button type="button" class="text-btn" data-testid="bypass-ended-dismiss" onclick={() => void app.dismissBypassEnded()}>Dismiss</button>
      </div>
    {/if}

    <main class="page" bind:this={page}>
      <div class="column">
        {#if app.screen === 'status'}
          <StatusScreen {app} {go} />
        {:else if app.screen === 'pairing'}
          <PairingScreen {app} />
        {:else if app.screen === 'folders'}
          <FoldersScreen {app} />
        {:else if app.screen === 'approvals'}
          <ApprovalsScreen {app} />
        {:else if app.screen === 'history'}
          <HistoryScreen {app} />
        {:else if app.screen === 'processes'}
          <ProcessesScreen {app} />
        {:else if app.screen === 'servers'}
          <ServersScreen {app} />
        {:else if app.screen === 'skills'}
          <SkillsScreen {app} />
        {:else if app.screen === 'sites'}
          <SitesScreen {app} />
        {:else if app.screen === 'help'}
          <HelpScreen />
        {:else if app.screen === 'about'}
          <AboutScreen {app} />
        {:else}
          <SettingsScreen {app} />
        {/if}
      </div>
    </main>
  </div>
{/if}

{#if app.closeAsked}
  <CloseNotice {app} />
{:else if app.quitAsked}
  <QuitNotice {app} />
{/if}

<style>
  /* A heading the keyboard moved to is not a control: no focus ring. */
  .page :global(h1[tabindex='-1']:focus) {
    outline: none;
  }

  .boot,
  .boot-error {
    height: 100%;
    display: grid;
    place-content: center;
    gap: var(--gm-space-5);
    padding: var(--gm-space-8);
  }

  .boot-error {
    place-content: center start;
    max-width: 720px;
  }

  .shell {
    height: 100%;
    display: grid;
    grid-template-rows: auto auto auto 1fr;
    min-width: 0;
  }

  .masthead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-5);
    padding: var(--gm-space-5) var(--gm-space-7) var(--gm-space-3);
  }

  .brand {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .wordmark {
    padding-top: 2px;
  }

  .link {
    display: flex;
    align-items: baseline;
    gap: var(--gm-space-3);
    font-weight: var(--gm-weight-strong);
  }

  .on {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    color: var(--gm-status-done-fg);
    align-self: center;
  }

  .off {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    color: var(--gm-text-muted);
    align-self: center;
  }

  .tabs {
    display: flex;
    gap: var(--gm-space-6);
    padding: 0 var(--gm-space-7);
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
    overflow-x: auto;
    overflow-y: hidden;
  }

  .tab {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-height: 40px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--gm-text-muted);
    font: inherit;
    font-weight: var(--gm-weight-strong);
    cursor: pointer;
    white-space: nowrap;
  }

  .tab:hover {
    color: var(--gm-text);
  }

  .tab[aria-current='page'] {
    color: var(--gm-text);
  }

  .tab[aria-current='page']::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: -1px;
    height: 3px;
    background: var(--gm-text);
  }

  .count {
    display: inline-grid;
    place-items: center;
    min-width: 20px;
    height: var(--gm-chip-height);
    padding: 0 var(--gm-space-2);
    border-radius: var(--gm-radius-sm);
    background: var(--st-bg);
    color: var(--st-fg);
    font-size: var(--gm-size-xs);
    line-height: var(--gm-leading-xs);
  }

  .band {
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
    margin: var(--gm-space-4) var(--gm-space-7) 0;
    padding: var(--gm-space-3) var(--gm-space-4);
    max-width: 780px;
    color: var(--gm-text);
  }

  .band > :global(svg) {
    color: var(--st-fg);
  }

  .band p {
    flex: 1;
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--gm-space-3);
  }

  .page {
    overflow-y: auto;
    min-height: 0;
    scroll-padding: var(--gm-space-6);
  }

  .column {
    max-width: 780px;
    padding: var(--gm-space-7) var(--gm-space-7) var(--gm-space-8);
  }
</style>

<script lang="ts">
  // The window: its own title bar, a menu of five places, and one page at a
  // time. Everything that is set once lives behind Settings, one click
  // further. A band over the page says when something waits, wherever the
  // user is, and the arm holds it up (Stage).
  import type { AppState, Screen } from './lib/state.svelte.ts';
  import Glyph from './lib/components/Glyph.svelte';
  import Mark from './lib/components/Mark.svelte';
  import TitleBar from './lib/components/TitleBar.svelte';
  import Stage from './lib/components/Stage.svelte';
  import type { GlyphName } from './generated/glyphs.ts';
  import StatusScreen from './screens/StatusScreen.svelte';
  import PairingScreen from './screens/PairingScreen.svelte';
  import FoldersScreen from './screens/FoldersScreen.svelte';
  import ApprovalsScreen from './screens/ApprovalsScreen.svelte';
  import HistoryScreen from './screens/HistoryScreen.svelte';
  import SettingsScreen from './screens/SettingsScreen.svelte';
  import LookScreen from './screens/LookScreen.svelte';
  import ProcessesScreen from './screens/ProcessesScreen.svelte';
  import ServersScreen from './screens/ServersScreen.svelte';
  import SkillsScreen from './screens/SkillsScreen.svelte';
  import SchedulesScreen from './screens/SchedulesScreen.svelte';
  import SitesScreen from './screens/SitesScreen.svelte';
  import AboutScreen from './screens/AboutScreen.svelte';
  import HelpScreen from './screens/HelpScreen.svelte';
  import QuitNotice from './screens/QuitNotice.svelte';
  import StartFailure from './screens/StartFailure.svelte';
  import CloseNotice from './screens/CloseNotice.svelte';
  import { refocus } from './lib/focus.ts';
  import { tick } from 'svelte';
  import { IN_SETTINGS } from './lib/places.ts';
  import { tr, trn } from './generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const PLACES: { id: Screen; label: string; glyph: GlyphName }[] = [
    { id: 'status', label: tr('Home'), glyph: 'home' },
    { id: 'approvals', label: tr('Approvals'), glyph: 'needs-approval' },
    { id: 'history', label: tr('History'), glyph: 'history' },
    { id: 'folders', label: tr('Folders'), glyph: 'folder' },
    { id: 'settings', label: tr('Settings'), glyph: 'settings' },
  ];
  /** Ctrl and a number open a page; the numbers are those of earlier versions. */
  const KEYS: Record<string, Screen | undefined> = {
    1: 'status',
    2: 'pairing',
    3: 'folders',
    4: 'approvals',
    5: 'history',
    6: 'settings',
    7: 'processes',
    8: 'help',
    9: 'about',
  };

  /** The place of the menu a page belongs to. */
  const place = $derived(IN_SETTINGS.has(app.screen) ? 'settings' : app.screen);
  let scrolled = $state(0);
  /** Whether the page comes from below in the menu, so it moves the other way. */
  let back = $state(false);
  let lastPlace = 0;
  $effect.pre(() => {
    const now = PLACES.findIndex((p) => p.id === place);
    back = now < lastPlace;
    lastPlace = now;
  });

  // The marker beside the menu stretches to the new place and draws in after.
  // Both edges are told from the top, so a window of another height does not move them.
  let marker = $state({ top: 0, end: 0, down: true });
  let rail = $state<HTMLElement | null>(null);
  // Another text size or spacing moves the places too.
  const placed = $derived({ at: place, text: app.look.text, spacing: app.look.spacing });
  $effect(() => {
    const { at } = placed;
    void tick().then(() => {
      const b = rail?.querySelector<HTMLElement>(`[data-place="${at}"]`);
      if (!b) return;
      const top = b.offsetTop;
      marker = { top, end: top + b.offsetHeight, down: top > marker.top };
    });
  });

  let page = $state<HTMLElement | null>(null);

  function go(s: Screen): void {
    app.screen = s;
    app.withdrawn = null;
    page?.scrollTo({ top: 0 });
  }

  // Ctrl+1 to Ctrl+9 open the pages by their numbers; the focus goes to
  // the page's heading, so the next Tab starts at the top of its page.
  function onkeydown(e: KeyboardEvent): void {
    if (!e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
    if (!app.ready || app.engine.state === 'failed' || app.closeAsked || app.quitAsked) return;
    const n = /^[1-9]$/.test(e.key) ? Number(e.key) : 0;
    const to = KEYS[n];
    if (!to) return;
    e.preventDefault();
    go(to);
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

<div class="window">
<TitleBar {app} />
{#if !app.ready && app.loadError === null}
  <div class="boot" aria-busy="true">
    <Mark size={48} />
  </div>
{:else if !app.ready}
  <div class="boot-error">
    <Mark size={48} />
    <h1 class="display d3">{tr('Galamay could not show its window.')}</h1>
    <p class="lg">{app.loadError}</p>
    <div>
      <button type="button" class="btn btn-ink" onclick={() => void app.start()}>{tr('Try again')}</button>
    </div>
  </div>
{:else if app.engine.state === 'failed'}
  <StartFailure {app} />
{:else}
  <div class="shell">
    <nav class="rail" aria-label={tr('Places')} bind:this={rail}>
      <span
        class="marker"
        class:down={marker.down}
        aria-hidden="true"
        style:top={`${String(marker.top)}px`}
        style:bottom={`calc(100% - ${String(marker.end)}px)`}
      ></span>
      {#each PLACES as p (p.id)}
        <button
          type="button"
          class="place"
          aria-current={place === p.id ? 'page' : undefined}
          data-place={p.id}
          data-testid={`tab-${p.id}`}
          data-rail-end={p.id === 'settings' ? '' : undefined}
          onclick={() => go(p.id)}
        >
          <Glyph name={p.glyph} size={20} />
          <span>{p.label}</span>
          {#if p.id === 'approvals' && waiting > 0}
            <span class="count" data-palette="approval" aria-label={trn(waiting, '{n} waiting', '{n} waiting')}>{waiting}</span>
          {/if}
          {#if p.id === 'settings' && runningCount > 0}
            <span class="count" data-palette="running" data-testid="menu-running" aria-label={trn(runningCount, '{n} program running', '{n} programs running')}>{runningCount}</span>
          {/if}
        </button>
      {/each}
    </nav>

    <div class="slot">
    {#if waiting > 0 && app.screen !== 'approvals' && app.screen !== 'status'}
      <div class="band raised reach" role="status" data-palette="approval" data-testid="approval-band">
        <Glyph name="needs-approval" size={20} />
        <p>
          <span class="strong">{trn(waiting, 'A request needs your answer.', '{n} requests need your answer.', { n: String(waiting) })}</span>
          <span class="muted">{tr('Nothing changes until you answer.')}</span>
        </p>
        <button type="button" class="btn btn-ink" onclick={() => go('approvals')}>{tr('Review')}</button>
      </div>
    {/if}

    {#if app.mode === 'bypass'}
      <div class="band raised reach" role="status" data-palette="running" data-testid="bypass-band">
        <Glyph name="running" size={20} />
        <p>
          <span class="strong">{tr('Bypass is on: every change runs without asking.')}</span>
          <span class="muted">{tr('It lasts until Galamay quits. File changes can still be undone; commands cannot.')}</span>
        </p>
        <button type="button" class="btn btn-ink" data-testid="bypass-off" disabled={app.busy.has('mode')} onclick={() => void app.setMode('manual')}
          >{tr('Back to Manual')}</button
        >
      </div>
    {:else if app.bypassEnded}
      <div class="band raised reach" role="status" data-palette="paused" data-testid="bypass-ended">
        <Glyph name="paused" size={20} />
        <p>
          <span class="strong">{tr('The approval mode is back to Manual.')}</span>
          <span class="muted">{tr('Bypass was on when Galamay last quit, and it lasts only until then.')}</span>
        </p>
        <button type="button" class="text-btn" data-testid="bypass-ended-dismiss" onclick={() => void app.dismissBypassEnded()}>{tr('Dismiss')}</button>
      </div>
    {/if}

    <main class="page" bind:this={page} onscroll={() => (scrolled = page?.scrollTop ?? 0)}>
      {#key app.screen}
      <div class="column" class:back>
        {#if place === 'settings' && app.screen !== 'settings'}
          <button type="button" class="text-btn up" data-testid="back-to-settings" onclick={() => go('settings')}><span class="left"><Glyph name="expand" size={16} /></span> {tr('Settings')}</button>
        {/if}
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
        {:else if app.screen === 'schedules'}
          <SchedulesScreen {app} />
        {:else if app.screen === 'sites'}
          <SitesScreen {app} />
        {:else if app.screen === 'help'}
          <HelpScreen {app} {go} />
        {:else if app.screen === 'about'}
          <AboutScreen {app} />
        {:else if app.screen === 'look'}
          <LookScreen {app} />
        {:else}
          <SettingsScreen {app} {go} part={app.screen} />
        {/if}
      </div>
      {/key}
    </main>
    </div>
    <Stage {app} {scrolled} scrollNow={() => page?.scrollTop ?? 0} onopen={() => go('approvals')} />
  </div>
{/if}
</div>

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

  /* The window's edge: Windows draws none round a window with its own title bar. */
  .window {
    position: relative;
    height: 100%;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
  }

  .shell {
    min-height: 0;
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
  }

  .slot {
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .rail {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--gm-space-2);
    min-width: 216px;
    padding: 17px 12px;
    border-right: var(--gm-border-hair) solid var(--gm-line);
  }

  :global(:root[data-text='large']) .rail {
    min-width: 232px;
  }

  :global(:root[data-text='larger']) .rail {
    min-width: 250px;
  }

  .place {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
    min-height: 50px;
    padding: 0 var(--gm-space-4);
    border: 0;
    border-radius: var(--gm-radius-root) var(--gm-radius-md) var(--gm-radius-md) var(--gm-radius-md);
    background: none;
    color: var(--gm-text-muted);
    font: inherit;
    font-size: calc(var(--gm-size-md) + 1px);
    font-weight: var(--gm-weight-strong);
    text-align: left;
    cursor: pointer;
    transition: color var(--gm-dur-tap) var(--gm-ease-reach);
  }

  :global(:root[data-spacing='compact']) .place {
    min-height: 42px;
  }

  .place:hover,
  .place[aria-current='page'] {
    color: var(--gm-text);
  }

  .place:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: -2px;
  }

  .place .count {
    margin-left: auto;
    flex: none;
  }

  .place :global(.glyph) {
    transition: transform var(--gm-dur-reach) var(--gm-ease-reach);
  }

  .place:active :global(.glyph) {
    transform: scale(0.88);
  }

  /* The arm put an answer in here. */
  :global(.place.bump .glyph) {
    animation: bump 420ms var(--gm-ease-reach);
  }

  @keyframes bump {
    35% {
      transform: scale(1.35) rotate(-14deg);
    }
  }

  /* A tapered bar, like the spine of a card. Its leading edge moves first. */
  .marker {
    position: absolute;
    left: 12px;
    right: 12px;
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-root) var(--gm-radius-md) var(--gm-radius-md) var(--gm-radius-md);
    transition:
      top calc(var(--gm-dur-reach) * 0.8) var(--gm-ease-reach),
      bottom calc(var(--gm-dur-reach) * 1.7) var(--gm-ease-reach);
  }

  .marker.down {
    transition:
      top calc(var(--gm-dur-reach) * 1.7) var(--gm-ease-reach),
      bottom calc(var(--gm-dur-reach) * 0.8) var(--gm-ease-reach);
  }

  .marker::before {
    content: '';
    position: absolute;
    inset: 0 auto 0 0;
    width: 5px;
    background: var(--gm-accent);
    clip-path: polygon(0 0, 100% 0, 30% 100%, 0 100%);
  }

  .left {
    display: inline-grid;
    transform: rotate(90deg);
  }

  .up {
    margin-left: -6px;
    margin-bottom: var(--gm-space-3);
  }

  /* A page comes in from the side of the menu it was chosen from, one part after another. */
  .column > :global(section > *) {
    animation: page-in var(--gm-dur-sheet) var(--gm-ease-reach) backwards;
  }

  .column > :global(section > *:nth-child(2)) {
    animation-delay: calc(var(--gm-dur-reach) * 0.12);
  }

  .column > :global(section > *:nth-child(3)) {
    animation-delay: calc(var(--gm-dur-reach) * 0.24);
  }

  .column > :global(section > *:nth-child(n + 4)) {
    animation-delay: calc(var(--gm-dur-reach) * 0.36);
  }

  .column {
    --page-from: -16px;
  }

  .column.back {
    --page-from: 16px;
  }

  @keyframes page-in {
    from {
      opacity: 0;
      transform: translateX(var(--page-from));
    }
  }

  .count {
    display: inline-grid;
    place-items: center;
    min-width: var(--gm-chip-height);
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
    margin: var(--gm-space-4) 38px 0;
    padding: var(--gm-space-3) var(--gm-space-4);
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
    position: relative;
    flex: 1;
    overflow-y: auto;
    min-height: 0;
    scroll-padding: var(--gm-space-6);
  }

  .column {
    max-width: 1080px;
    padding: var(--gm-space-7) 38px var(--gm-space-8);
  }
</style>

<script lang="ts">
  // The window's own title bar: the name, the connection, light or dark, and
  // the three window buttons. Its empty part moves the window, and a double
  // click there fills the screen, as on any other window.
  import { onMount } from 'svelte';
  import type { AppState, Screen } from '../state.svelte.ts';
  import { spill } from '../ink.ts';
  import Glyph from './Glyph.svelte';
  import Mark from './Mark.svelte';
  import ModeMenu from './ModeMenu.svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let { app, go }: { app: AppState; go: (s: Screen) => void } = $props();

  /** Something of the AI is going on: one button ends all of it, from any page. */
  const busy = $derived(app.runningProcesses.length > 0 || app.history.some((h) => h.live));

  async function stopAll(): Promise<void> {
    const r = await app.stopAll();
    if (!r.ok && r.error.code !== 'busy') app.notice(r.error.message);
  }

  let full = $state(false);

  // Windows can fill or restore the window by itself (Win+Up, a drag to the top).
  onMount(() => {
    const check = (): void => {
      full = window.outerWidth >= window.screen.availWidth && window.outerHeight >= window.screen.availHeight;
    };
    check();
    window.addEventListener('resize', check);
    return () => window.removeEventListener('resize', check);
  });

  function press(e: PointerEvent): void {
    if (e.button !== 0 || (e.target as Element).closest('button, [data-nodrag]')) return;
    e.preventDefault();
    if (e.detail < 2) void app.windowControl('drag');
  }

  async function fill(): Promise<void> {
    full = await app.windowControl('maximize');
  }

  function double(e: MouseEvent): void {
    if (!(e.target as Element).closest('button, [data-nodrag]')) void fill();
  }

  /** Whether the window is dark now, by choice or because Windows is. */
  function isDark(): boolean {
    const t = app.look.theme;
    return t === 'dark' || (t === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
  }

  function ink(e: MouseEvent): void {
    const to = isDark() ? 'light' : 'dark';
    const still = app.look.style !== 'lively' || window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    spill(e.currentTarget as Element, still, () => void app.setLook({ theme: to }));
  }
</script>

<!-- The bar is for the pointer only: Windows' own keys (Win+arrows, Alt+Space, Alt+F4) do the same. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<header class="bar" onpointerdown={press} ondblclick={double} data-testid="titlebar">
  <div class="brand">
    <Mark size={32} />
    <span class="display d1 wordmark">Galamay</span>
  </div>
  {#if busy}
    <button type="button" class="stop" data-testid="stop-all" disabled={app.busy.has('stop-all')} onclick={() => void stopAll()}><Glyph name="stop" size={16} /> {tr('Stop everything')}</button>
  {/if}
  <ModeMenu {app} />
  <button type="button" class="link" data-testid="connection" onclick={() => go('pairing')}>
    {#if app.engine.state === 'starting'}
      <span class="muted">{tr('Starting')}</span>
    {:else if app.engine.state === 'stopped'}
      <span class="muted">{tr('Quitting')}</span>
    {:else if app.status?.connected}
      <span class="on"><Glyph name="connected" size={16} />{` ${tr('Connected')}`}</span>
    {:else if app.engine.state === 'running'}
      <span class="off"><Glyph name="disconnected" size={16} />{` ${tr('Not connected')}`}</span>
    {/if}
  </button>
  <div class="buttons">
    <button type="button" class="wb" aria-label={tr('Light or dark')} data-testid="ink" onclick={ink}><span class="half"></span></button>
    <button type="button" class="wb" aria-label={tr('Minimize')} data-testid="win-min" onclick={() => void app.windowControl('minimize')}
      ><Glyph name="win-min" size={16} /></button
    >
    <button type="button" class="wb" aria-label={full ? tr('Restore') : tr('Maximize')} data-testid="win-max" onclick={() => void fill()}
      ><Glyph name="win-max" size={16} /></button
    >
    <button type="button" class="wb close" aria-label={tr('Close')} data-testid="win-close" onclick={() => void app.windowControl('close')}
      ><Glyph name="close" size={16} /></button
    >
  </div>
</header>

<style>
  .bar {
    position: relative;
    z-index: 10;
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
    height: 50px;
    padding-left: 18px;
    background: var(--gm-bg);
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
    user-select: none;
    cursor: default;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    flex: 1;
  }

  .wordmark {
    font-size: 22px;
    line-height: 28px;
    padding-top: 2px;
  }

  /* A row of its own, or the glyph would stand on the line of the words and lift them. */
  .link,
  .stop {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-3);
    height: 34px;
    padding: 0 var(--gm-space-3);
    border: var(--gm-border-hair) solid transparent;
    border-radius: var(--gm-radius-sm);
    background: none;
    color: var(--gm-text);
    font: inherit;
    font-weight: var(--gm-weight-strong);
    white-space: nowrap;
    cursor: pointer;
  }

  .stop {
    font-size: var(--gm-size-sm);
    border-color: var(--gm-line-strong);
  }

  .link:hover,
  .stop:hover:not(:disabled) {
    background: var(--gm-sunk);
  }

  .stop:disabled {
    color: var(--gm-text-faint);
    border-style: dashed;
  }

  .link:focus-visible,
  .stop:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: -1px;
  }

  /* A narrow window keeps the glyphs and drops the words; the names stay for screen readers. */
  @media (max-width: 820px) {
    .wordmark {
      display: none;
    }

    .bar {
      gap: var(--gm-space-3);
    }
  }

  .on,
  .off {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-3);
    white-space: nowrap;
  }

  .on {
    color: var(--gm-status-done-fg);
  }

  .off {
    color: var(--gm-text-muted);
  }

  .buttons {
    display: flex;
    align-self: stretch;
  }

  .wb {
    display: grid;
    place-items: center;
    width: 48px;
    border: 0;
    padding: 0;
    background: none;
    color: var(--gm-text);
    cursor: default;
    transition: background-color var(--gm-dur-tap) var(--gm-ease-reach);
  }

  .wb:hover {
    background: var(--gm-sunk);
  }

  .wb:active {
    background: var(--gm-line);
  }

  .wb:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: -4px;
  }

  .close:hover {
    background: var(--gm-text);
    color: var(--gm-bg);
  }

  /* A disc, half inked. */
  .half {
    width: 17px;
    height: 17px;
    border: 2px solid currentColor;
    border-radius: 50%;
    position: relative;
    overflow: hidden;
  }

  .half::before {
    content: '';
    position: absolute;
    inset: 0 50% 0 0;
    background: currentColor;
  }
</style>

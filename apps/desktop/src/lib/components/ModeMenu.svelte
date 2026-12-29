<script lang="ts">
  // The approval mode, in the title bar on every page: one word, and one
  // click to another. Raising it asks only while changes wait, since those
  // would run at once.
  import type { AppState } from '../state.svelte.ts';
  import type { ApprovalMode } from '../types.ts';
  import { MODES, asksFirst, modeInfo } from '../modes.ts';
  import { refocus } from '../focus.ts';
  import ModeConfirm from '../../screens/ModeConfirm.svelte';
  import Glyph from './Glyph.svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let open = $state(false);
  let raising = $state<ApprovalMode | null>(null);
  let error = $state<string | null>(null);
  let button = $state<HTMLButtonElement | null>(null);
  let box = $state<HTMLElement | null>(null);

  const mode = $derived(app.mode);

  function show(): void {
    open = true;
    error = null;
    refocus(() => box?.querySelector<HTMLElement>('[aria-checked="true"]'));
  }

  function hide(back = true): void {
    open = false;
    if (back) refocus(() => button);
  }

  async function pick(to: ApprovalMode, from: ApprovalMode): Promise<void> {
    if (to === from) {
      hide();
      return;
    }
    if (asksFirst(from, to, app.waitingCount)) {
      hide(false);
      raising = to;
      return;
    }
    const r = await app.setMode(to);
    if (r.ok) hide();
    else error = r.error.message;
  }

  function closed(): void {
    raising = null;
    refocus(() => button);
  }

  function onkeydown(e: KeyboardEvent): void {
    if (!open || !box) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      hide();
      return;
    }
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const items = [...box.querySelectorAll<HTMLElement>('[role="menuitemradio"]')];
    const at = items.findIndex((i) => i === document.activeElement);
    items[(at + step + items.length) % items.length]?.focus();
  }

  function onpointerdown(e: PointerEvent): void {
    if (open && !box?.contains(e.target as Node) && !button?.contains(e.target as Node)) open = false;
  }

  /** Tab leaves the menu, and then it is in the way. */
  function onfocusout(e: FocusEvent): void {
    if (e.relatedTarget && !box?.contains(e.relatedTarget as Node)) open = false;
  }
</script>

<svelte:window {onkeydown} {onpointerdown} />

{#if mode !== null}
  <div class="mode" data-nodrag>
    <button
      type="button"
      class="word"
      data-testid="mode-button"
      data-mode={mode}
      aria-haspopup="menu"
      aria-expanded={open}
      aria-label={tr('Approval mode: {mode}', { mode: modeInfo(mode).label })}
      bind:this={button}
      onclick={() => (open ? hide() : show())}
    >
      <span>{modeInfo(mode).label}</span><span class="chev" class:up={open}><Glyph name="expand" size={16} /></span>
    </button>
    {#if open}
      <div class="menu raised reach" role="menu" tabindex="-1" aria-label={tr('Approval mode')} data-testid="mode-menu" bind:this={box} {onfocusout}>
        {#each [...MODES].reverse() as m (m.value)}
          <button
            type="button"
            role="menuitemradio"
            aria-checked={m.value === mode}
            class="item"
            data-testid={`mode-pick-${m.value}`}
            disabled={app.busy.has('mode')}
            onclick={() => void pick(m.value, mode)}
          >
            <span class="strong">{m.label}</span>
            <span class="sm muted">{m.short}</span>
          </button>
        {/each}
        {#if error}<p class="sm error" role="alert" data-testid="mode-menu-error">{say(error)}</p>{/if}
        <p class="xs muted foot">{tr('File changes can be undone. Commands cannot.')}</p>
      </div>
    {/if}
    {#if raising}<ModeConfirm {app} to={raising} onclose={closed} />{/if}
  </div>
{/if}

<style>
  .mode {
    position: relative;
  }

  .word {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    height: 34px;
    padding: 0 var(--gm-space-3) 0 var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line);
    border-radius: var(--gm-radius-root) var(--gm-radius-md) var(--gm-radius-md) var(--gm-radius-md);
    background: none;
    color: var(--gm-text);
    font: inherit;
    font-size: var(--gm-size-sm);
    font-weight: var(--gm-weight-strong);
    white-space: nowrap;
    cursor: pointer;
  }

  .word:hover,
  .word[aria-expanded='true'] {
    background: var(--gm-sunk);
    border-color: var(--gm-line-strong);
  }

  .word:focus-visible,
  .item:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: -1px;
  }

  .chev {
    display: inline-grid;
    color: var(--gm-text-muted);
    transition: transform var(--gm-dur-tap) var(--gm-ease-reach);
  }

  .chev.up {
    transform: rotate(180deg);
  }

  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 8px);
    z-index: 20;
    display: grid;
    width: min(380px, calc(100vw - 32px));
    max-height: calc(100vh - 80px);
    overflow-y: auto;
    padding: var(--gm-space-3);
    user-select: none;
  }

  .item {
    position: relative;
    display: grid;
    gap: 1px;
    padding: var(--gm-space-3) var(--gm-space-4) var(--gm-space-3) var(--gm-space-5);
    border: 0;
    border-radius: var(--gm-radius-sm);
    background: none;
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .item:hover:not(:disabled) {
    background: var(--gm-sunk);
  }

  /* The one in force has the menu's own mark: a tapered bar. */
  .item[aria-checked='true']::before {
    content: '';
    position: absolute;
    inset: 8px auto 8px 2px;
    width: 5px;
    background: var(--gm-accent);
    clip-path: polygon(0 0, 100% 0, 30% 100%, 0 100%);
  }

  .foot,
  .error {
    margin: var(--gm-space-2) var(--gm-space-4) var(--gm-space-2) var(--gm-space-5);
    font-weight: var(--gm-weight-regular);
  }
</style>

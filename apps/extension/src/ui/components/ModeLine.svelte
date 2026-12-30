<script lang="ts">
  // The Galamay app's approval mode in one line (docs/protocol.md section 7,
  // "Approval modes"). The browser can only step it down: while the mode asks
  // less than Manual there is one button, "Ask me first". Turning it back on
  // is done in the app, so nothing in the browser can make Galamay ask less
  // than the user chose there.
  import type { ApprovalMode } from '../../shared/protocol.ts';
  import { MODE_WORDS } from '../../shared/approval-modes.ts';
  import { say, tr, trKey } from '../../generated/i18n/tr.ts';

  let {
    mode,
    pending,
    note,
    canChange,
    onlower,
  }: {
    /** Null until the app has named its mode in this session. */
    mode: ApprovalMode | null;
    pending: boolean;
    note: string | null;
    /** The app is connected and its word about tasks is trusted (after `synced`). */
    canChange: boolean;
    onlower: (mode: ApprovalMode) => void;
  } = $props();

  /** "Ask me first" was pressed here: once it is Manual, say where it is turned back on. */
  let asked = $state(false);

  /** The button that had the focus is gone: the line in its place takes it. */
  function takeFocus(el: HTMLElement): void {
    if (document.activeElement === document.body) el.focus();
  }
</script>

{#if mode !== null}
  <div class="mode sm" data-testid="approval-mode" data-mode={mode}>
    <p class="line">
      <span class="muted">{tr('Mode:')}</span>
      <span class="strong" data-testid="approval-mode-name">{trKey(MODE_WORDS[mode].name)}</span>
      {#if mode !== 'manual'}
        <button
          type="button"
          class="text-btn sm"
          data-testid="mode-lower-manual"
          disabled={!canChange || pending}
          onclick={() => {
            asked = true;
            onlower('manual');
          }}>{tr('Ask me first')}</button
        >
      {/if}
    </p>
    {#if asked && mode === 'manual'}
      <p class="muted" role="status" tabindex="-1" use:takeFocus data-testid="mode-raise-note">{tr('Turn it back on in the Galamay app.')}</p>
    {/if}
    {#if pending}<p class="muted" role="status" data-testid="mode-pending">{tr('Asking the Galamay app to change the mode.')}</p>{/if}
    {#if note}<p role="status" data-testid="mode-note">{say(note)}</p>{/if}
  </div>
{/if}

<style>
  .mode {
    display: grid;
    min-width: 0;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-2);
  }
</style>

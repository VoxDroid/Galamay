<script lang="ts">
  // The Galamay app's approval mode (docs/protocol.md section 7, "Approval
  // modes"): which changes to the user's files go ahead without asking. The
  // panel shows the mode the app last named and can only step it down,
  // toward Manual: a mode that asks less is turned on in the Galamay app, so
  // nothing in the browser can make Galamay ask less than the user chose
  // there. Bypass carries a standing warning; Auto a quieter one.
  import { APPROVAL_MODES, type ApprovalMode } from '../../shared/protocol.ts';
  import { EVERY_MODE_WORDS, MODE_WORDS, modeWarning } from '../../shared/approval-modes.ts';
  import Glyph from './Glyph.svelte';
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

  /** The modes below the one in force, strictest first. */
  const lower = $derived(mode === null ? [] : APPROVAL_MODES.slice(0, APPROVAL_MODES.indexOf(mode)));
  const warning = $derived(mode === null ? null : modeWarning(mode));
</script>

<section class="mode-row" data-testid="approval-mode" data-mode={mode ?? 'unknown'} aria-label={tr('Approval mode')}>
  <p class="sm">
    <span class="strong">{tr('Approval mode:')}</span>
    {#if mode === null}
      <span class="muted" data-testid="approval-mode-name">{tr('not known yet')}</span>
    {:else}
      <span class="strong" data-testid="approval-mode-name">{trKey(MODE_WORDS[mode].name)}</span>
    {/if}
  </p>
  {#if mode === null}
    <p class="sm muted">{tr('The Galamay app says which changes it lets through without asking once it is connected.')}</p>
  {:else}
    <p class="sm muted" data-testid="approval-mode-line">{trKey(MODE_WORDS[mode].line)}</p>
  {/if}

  {#if warning}
    <div class="warn" class:strong-warn={warning.level === 'bypass'} data-testid="mode-warning" data-level={warning.level} role="status">
      <span class="warn-glyph"><Glyph name={warning.level === 'bypass' ? 'blocked' : 'needs-approval'} size={16} /></span>
      <p class="sm"><span class="strong">{trKey(warning.lead)}</span>{` ${trKey(warning.text)}`}</p>
    </div>
  {/if}

  {#if lower.length > 0}
    <div class="lower">
      {#each lower as m (m)}
        <button type="button" class="btn btn-outline" data-testid={`mode-lower-${m}`} disabled={!canChange || pending} onclick={() => onlower(m)}
          >{tr('Switch to {name}', { name: trKey(MODE_WORDS[m].name) })}</button
        >
      {/each}
    </div>
  {/if}
  {#if mode !== null}
    <details class="exact sm">
      <summary class="strong">{tr('What holds in every mode')}</summary>
      <p class="muted" data-testid="approval-mode-every">{trKey(EVERY_MODE_WORDS)}</p>
      {#if mode !== 'bypass'}
        <p class="muted" data-testid="mode-raise-note">{tr('To let Galamay ask less, change the approval mode in the Galamay app.')}</p>
      {/if}
    </details>
  {/if}
  {#if pending}<p class="sm muted" role="status" data-testid="mode-pending">{tr('Asking the Galamay app to change the mode.')}</p>{/if}
  {#if note}<p class="sm" role="status" data-testid="mode-note">{say(note)}</p>{/if}
</section>

<style>
  .mode-row {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .exact > summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .warn {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-2) var(--gm-space-3);
    background: var(--gm-sunk);
    border-left: 3px solid var(--gm-line-strong);
    border-radius: 0 var(--gm-radius-sm) var(--gm-radius-sm) 0;
  }

  /* Bypass: the strongest edge the panel has, and the blocked mark's colour. */
  .strong-warn {
    border-left-color: var(--gm-text);
  }

  .strong-warn .warn-glyph {
    color: var(--gm-status-blocked-mark);
  }

  .warn-glyph {
    display: inline-flex;
    margin-top: 1px;
    color: var(--gm-text-muted);
  }

  .lower {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2);
  }
</style>

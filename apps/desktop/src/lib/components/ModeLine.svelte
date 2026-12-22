<script lang="ts">
  // The approval mode in force, in one compact line with what it lets run
  // without asking; shown on the Approvals screen.
  import type { AppState } from '../state.svelte.ts';
  import { modeInfo } from '../modes.ts';
  import { tr } from '../../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const info = $derived(app.mode ? modeInfo(app.mode) : null);
</script>

{#if info}
  <div class="mode" data-testid="mode-line" data-mode={info.value}>
    <p>
      <span class="strong">{tr('Approval mode: {label}.', { label: info.label })}</span>
      <span class="muted">{info.short}</span>
      <button type="button" class="text-btn sm" data-testid="mode-change" onclick={() => (app.screen = 'settings')}>{tr('Change')}</button>
    </p>
    {#if app.modeNote}<p class="sm muted" role="status" data-testid="mode-note">{app.modeNote}</p>{/if}
  </div>
{/if}

<style>
  .mode {
    display: grid;
    gap: var(--gm-space-1);
    padding: var(--gm-space-3) var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    max-width: none;
  }

  .mode p {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
  }

  .text-btn {
    min-height: 24px;
  }
</style>

<script lang="ts">
  // Shown instead of the app when the engine could not start: what happened
  // in plain words, what to do, and the engine's own words for reference.
  import type { AppState } from '../lib/state.svelte.ts';
  import Mark from '../lib/components/Mark.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const failure = $derived(app.engine.state === 'failed' ? app.engine : null);
  let error = $state<string | null>(null);

  const TITLES = {
    ports: tr('Galamay could not open its connection.'),
    in_use: tr('Galamay is already running.'),
    data_folder: tr('Galamay could not use its data folder.'),
    journal: tr('Galamay could not open its journal.'),
    other: tr('Galamay could not start.'),
  } as const;

  async function retry(): Promise<void> {
    const r = await app.retryStart();
    error = r.ok ? null : r.error.message;
  }
</script>

<div class="failure" data-testid="start-failure">
  <Mark size={48} />
  {#if failure}
    <h1 class="display d3" data-testid="failure-title">{TITLES[failure.kind]}</h1>
    <p class="lg" data-testid="failure-message"><SafeText value={say(failure.message)} max={1000} /></p>
    <p class="muted">
      {tr('Nothing on your computer was changed. Until Galamay starts, the browser extension cannot connect and no chat can use your files.')}
    </p>
    {#if error && say(error) !== say(failure.message)}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} />{/if}
    <div class="actions">
      <button type="button" class="btn btn-ink" data-testid="retry" disabled={app.busy.has('retry')} onclick={retry}>{tr('Try again')}</button>
      <button type="button" class="btn btn-outline" disabled={app.busy.has('quit')} onclick={() => void app.quit()}>{tr('Quit Galamay')}</button>
    </div>
    <details class="more">
      <summary class="sm strong"><span class="chev"><Glyph name="expand" size={16} /></span> {tr('Details for support')}</summary>
      <div class="well">
        <p class="sm"><span class="muted">{tr('Data folder')}</span></p>
        <PathText value={app.dataDir} raw />
        <p class="sm detail"><span class="muted">{tr('What the engine said')}</span></p>
        <p class="mono sm untrusted"><SafeText value={failure.detail} max={2000} /></p>
      </div>
    </details>
  {/if}
</div>

<style>
  .failure {
    height: 100%;
    overflow-y: auto;
    display: grid;
    align-content: center;
    gap: var(--gm-space-5);
    padding: var(--gm-space-8);
    max-width: 760px;
  }

  .actions {
    display: flex;
    gap: var(--gm-space-3);
    flex-wrap: wrap;
  }

  .more summary {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    min-height: var(--gm-hit-min);
    cursor: pointer;
    list-style: none;
  }

  .more summary::-webkit-details-marker {
    display: none;
  }

  .chev {
    display: inline-flex;
    transform: rotate(-90deg);
    transition: transform var(--gm-dur-reach) var(--gm-ease-reach);
  }

  .more[open] .chev {
    transform: none;
  }

  .more[open] summary {
    margin-bottom: var(--gm-space-3);
  }

  .well {
    display: grid;
    gap: var(--gm-space-2);
  }

  .detail {
    margin-top: var(--gm-space-3);
  }
</style>

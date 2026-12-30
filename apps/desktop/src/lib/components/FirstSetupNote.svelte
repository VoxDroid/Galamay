<script lang="ts">
  // What a new copy set up by itself when its first browser paired: said once
  // on Home, each line with the way to change it. A line whose thing was
  // changed since is not shown.
  import type { AppState, Screen } from '../state.svelte.ts';
  import Alert from './Alert.svelte';
  import PathText from './PathText.svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let { app, go }: { app: AppState; go: (s: Screen) => void } = $props();

  const folder = $derived(app.scopes.find((s) => s.path === app.firstSetup?.folder)?.path ?? null);
  const starts = $derived(app.firstSetup?.starts_with_computer === true && app.startAtLogin);
  let error = $state<string | null>(null);

  async function stayOff(): Promise<void> {
    const r = await app.setStartAtLogin(false);
    error = r.ok ? null : r.error.message;
  }
</script>

{#if folder !== null || starts}
  <div class="note" data-testid="first-setup">
    {#if folder !== null}
      <div class="line">
        <p><span class="muted">{tr('The AI works in this folder:')}</span> <PathText value={folder} /></p>
        <button type="button" class="text-btn sm" data-testid="first-folder" onclick={() => go('folders')}>{tr('Add or change folders')}</button>
      </div>
    {/if}
    {#if starts}
      <div class="line">
        <p class="muted">{tr('Galamay starts with your computer, in the tray.')}</p>
        <button type="button" class="text-btn sm" data-testid="first-start-off" disabled={app.busy.has('settings')} onclick={() => void stayOff()}>{tr('Turn this off')}</button>
      </div>
    {/if}
    {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="first-setup-error" />{/if}
    <div><button type="button" class="btn btn-outline" data-testid="first-seen" onclick={() => void app.dismissFirstSetup()}>{tr('Fine')}</button></div>
  </div>
{/if}

<style>
  .note {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
    padding: var(--gm-space-4) 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-1) var(--gm-space-5);
  }

  .line p {
    min-width: 0;
  }
</style>

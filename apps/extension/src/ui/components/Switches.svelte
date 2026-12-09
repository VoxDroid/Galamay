<script lang="ts">
  // The switches at the top of the side panel: Galamay on or off in this
  // browser, on or off on the site of the tab shown, and whether Galamay's
  // own text in the chat is collapsed into a chip. Kept by the
  // background with the send records, so they outlive a browser restart, and
  // applied at once to every open chat page.
  import type { Settings, TaskView } from '../../shared/internal.ts';
  import Alert from './Alert.svelte';

  let {
    settings,
    site,
    task,
    onswitch,
    oncollapse,
  }: {
    settings: Settings;
    /** The supported site of the tab shown, if any. */
    site: { id: string; name: string } | null;
    /** The latest task of the tab shown. */
    task: TaskView | null;
    onswitch: (on: boolean, provider?: string) => void;
    oncollapse: (on: boolean) => void;
  } = $props();

  const siteOn = $derived(site === null || !settings.offSites.includes(site.id));
  const here = $derived(settings.on && siteOn);
  /** A task of this tab that still waits for something from the chat page. */
  const held = $derived(task !== null && task.gone !== true && (task.state === 'running' || task.state === 'waiting_approval' || task.state === 'paused'));
</script>

<section class="switches" data-testid="switches" data-on={settings.on} aria-label="Galamay on or off">
  <label class="switch">
    <input
      type="checkbox"
      role="switch"
      checked={settings.on}
      data-testid="switch-on"
      onchange={(e) => onswitch(e.currentTarget.checked)}
    />
    <span class="strong">{settings.on ? 'Galamay is on' : 'Galamay is off'}</span>
  </label>
  {#if !settings.on}
    <p class="sm muted" data-testid="off-note">
      Galamay leaves every chat page alone: nothing is added to your messages, nothing is typed and nothing is read. The link to the app stays.
    </p>
  {:else if site !== null}
    <label class="switch sm">
      <input
        type="checkbox"
        role="switch"
        checked={siteOn}
        data-testid="switch-site"
        onchange={(e) => onswitch(e.currentTarget.checked, site.id)}
      />
      <span>On {site.name}</span>
    </label>
    {#if !siteOn}
      <p class="sm muted" data-testid="off-note">Galamay leaves {site.name} alone and works on the other chat sites.</p>
    {/if}
  {/if}
  {#if settings.on}
    <label class="switch sm">
      <input type="checkbox" checked={settings.collapse} data-testid="switch-collapse" onchange={(e) => oncollapse(e.currentTarget.checked)} />
      <span>Collapse Galamay's text in the chat (instructions and results show as one line with Show)</span>
    </label>
  {/if}
  {#if !here && held}
    <Alert kind="note" text="Galamay is switched off in the browser. Switch it on to let the task go on." testid="switched-off-task" />
  {/if}
</section>

<style>
  .switches {
    display: grid;
    gap: var(--gm-space-2);
  }

  .switch {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }
</style>

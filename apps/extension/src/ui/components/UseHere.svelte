<script lang="ts">
  // What has to stay in view while it applies: the button that lets Galamay
  // work in this chat ("Only when I ask"), and the warning that a task of this
  // tab cannot go on because Galamay is not used on the page.
  import type { Settings, TaskView } from '../../shared/internal.ts';
  import Alert from './Alert.svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    settings,
    site,
    chat,
    task,
    onuse,
  }: {
    settings: Settings;
    /** The supported site of the tab shown, if any. */
    site: { id: string } | null;
    /** The chat page of the tab shown, when it is one Galamay can work in, and whether Galamay is used in it. */
    chat: { inUse: boolean } | null;
    /** The latest task of the tab shown. */
    task: TaskView | null;
    onuse: (on: boolean) => void;
  } = $props();

  const siteOn = $derived(site === null || !settings.offSites.includes(site.id));
  const here = $derived(siteOn && (settings.mode === 'every' || (settings.mode === 'ask' && chat?.inUse === true)));
  const offer = $derived(settings.mode === 'ask' && siteOn && chat?.inUse === false);
  /** A task of this tab that still waits for something from the chat page. */
  const held = $derived(task !== null && task.gone !== true && (task.state === 'running' || task.state === 'waiting_approval' || task.state === 'paused'));
  /** The button was pressed here: once Galamay works in the chat, a line says so where the button was. */
  let pressed = $state(false);

  /** The button that had the focus is gone: the line in its place takes it. */
  function takeFocus(el: HTMLElement): void {
    if (document.activeElement === document.body) el.focus();
  }
</script>

{#if offer}
  <div class="use" data-testid="not-in-use">
    <button
      type="button"
      class="btn btn-ink"
      data-testid="use-chat"
      onclick={() => {
        pressed = true;
        onuse(true);
      }}>{tr('Use Galamay in this chat')}</button
    >
    <p class="sm muted">{tr("Galamay's instructions go in front of your next message here, once.")}</p>
  </div>
{:else if pressed && here && settings.mode === 'ask'}
  <p class="sm muted" role="status" tabindex="-1" use:takeFocus data-testid="used-here">{tr('Galamay is used in this chat now.')}</p>
{/if}
{#if !here && held}
  {#if settings.mode === 'ask' && siteOn}
    <Alert kind="note" text={tr('Galamay is not in use in this chat. Choose Use Galamay in this chat to let the task go on.')} testid="switched-off-task" />
  {:else}
    <Alert kind="note" text={tr('Galamay is switched off in the browser. Switch it on to let the task go on.')} testid="switched-off-task" />
  {/if}
{/if}

<style>
  .use {
    display: grid;
    gap: var(--gm-space-2);
    justify-items: start;
  }
</style>

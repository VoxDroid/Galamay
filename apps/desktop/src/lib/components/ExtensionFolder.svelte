<script lang="ts">
  // Loading the extension from the folder the app keeps up to date: the one
  // thing a new user does by hand, in three lines. A program cannot open the
  // browser's extensions page, so its address is there to copy.
  import { AppFailure } from '../backend.ts';
  import type { AppState } from '../state.svelte.ts';
  import Alert from './Alert.svelte';
  import CopyButton from './CopyButton.svelte';
  import PathText from './PathText.svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let { app, folder }: { app: AppState; folder: string } = $props();

  const PAGE = 'chrome://extensions';
  let error = $state<string | null>(null);

  async function show(): Promise<void> {
    error = null;
    try {
      await app.backend.openExtensionFolder();
    } catch (e) {
      error = AppFailure.from(e).message;
    }
  }
</script>

<ol class="load" data-testid="extension-folder">
  <li>
    {tr('In Chrome, Edge or Brave, open this address:')}
    <span class="line"><span class="mono">{PAGE}</span><CopyButton text={PAGE} what={tr('Copy the address of the extensions page')} testid="extension-page-copy" /></span>
  </li>
  <li>{tr('Turn on Developer mode there.')}</li>
  <li>
    {tr('Press Load unpacked and choose this folder, or drop the folder on that page:')}
    <span class="line">
      <PathText value={folder} raw copy={tr('Copy the location of the folder')} copyTestid="extension-folder-copy" />
      <button type="button" class="text-btn sm" data-testid="extension-folder-show" onclick={() => void show()}>{tr('Show the folder')}</button>
    </span>
  </li>
</ol>
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="extension-folder-error" />{/if}

<style>
  .load {
    margin: 0;
    padding-left: 1.3em;
    display: grid;
    gap: var(--gm-space-3);
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-4);
    min-width: 0;
  }
</style>

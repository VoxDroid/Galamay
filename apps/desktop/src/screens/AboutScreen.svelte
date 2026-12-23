<script lang="ts">
  // Who makes Galamay, its version and licence, and where its data is.
  // The only thing here that reaches the network is the look for a newer
  // version, on GitHub; the project's page opens in the browser when asked.
  import type { AppState } from '../lib/state.svelte.ts';
  import { AppFailure } from '../lib/backend.ts';
  import Mark from '../lib/components/Mark.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import Updates from './Updates.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const PAGE = 'https://github.com/VoxDroid/Galamay';
  let error = $state<string | null>(null);

  async function openPage(): Promise<void> {
    try {
      await app.backend.openProjectPage();
      error = null;
    } catch (e) {
      error = AppFailure.from(e).message;
    }
  }
</script>

<section aria-labelledby="about-title" class="screen">
  <div class="head">
    <Mark size={48} />
    <h1 id="about-title" class="display d2">Galamay</h1>
  </div>
  <p class="lg" data-testid="about-pitch">{tr('Turns web AI chats like ChatGPT and Gemini into agents on your computer.')}</p>
  <dl class="facts">
    <div><dt class="muted">{tr('Version')}</dt><dd data-testid="about-version">{app.appVersion}</dd></div>
    <div><dt class="muted">{tr('Made by')}</dt><dd>{tr('Developed by VoxDroid')}</dd></div>
    <div>
      <dt class="muted">{tr('Project')}</dt>
      <dd class="page">
        <button type="button" class="text-btn" data-testid="about-page" onclick={() => void openPage()}>{PAGE}</button>
        <CopyButton text={PAGE} what={tr('Copy the address')} testid="about-page-copy" />
      </dd>
    </div>
    <div><dt class="muted">{tr('Licence')}</dt><dd>{tr('MIT or Apache 2.0, at your choice')}</dd></div>
    <div>
      <dt class="muted">{tr('Data folder')}</dt>
      <dd><PathText value={app.dataDir} copy={tr('Copy the folder path')} copyTestid="about-data-dir-copy" /></dd>
    </div>
  </dl>
  <Updates {app} />
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="about-error" />{/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
  }

  .facts {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
  }

  .facts > div {
    display: grid;
    grid-template-columns: 9rem 1fr;
    gap: var(--gm-space-4);
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .page {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
  }
</style>

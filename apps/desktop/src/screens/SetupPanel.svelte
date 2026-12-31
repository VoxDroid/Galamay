<script lang="ts">
  // Everything a new copy needs, on one page: the extension, the code, a
  // folder. Each line ticks itself off. What Galamay then does without
  // asking is said here, once, beside the way to change it.
  import type { AppState } from '../lib/state.svelte.ts';
  import { AppFailure } from '../lib/backend.ts';
  import { hasArm } from '../lib/look.ts';
  import { modeInfo } from '../lib/modes.ts';
  import Alert from '../lib/components/Alert.svelte';
  import ExtensionFolder from '../lib/components/ExtensionFolder.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import PairingCode from '../lib/components/PairingCode.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const paired = $derived(app.status?.paired_origin != null);
  const folder = $derived(app.scopes.find((s) => s.exists) ?? null);
  let error = $state<string | null>(null);

  async function getIt(): Promise<void> {
    error = null;
    try {
      await app.backend.openNewestRelease();
    } catch (e) {
      error = AppFailure.from(e).message;
    }
  }

  async function choose(): Promise<void> {
    error = null;
    const r = await app.pickFolder();
    if (r.error) {
      error = r.error.code === 'busy' ? null : r.error.message;
      return;
    }
    if (!r.path) return;
    const added = await app.addFolder(r.path, 'read_write');
    if (!added.ok) error = added.error.message;
  }

  async function setMode(to: 'manual' | 'bypass'): Promise<void> {
    const r = await app.setMode(to);
    error = r.ok ? null : r.error.message;
  }
</script>

<div class="hero" class:arm={hasArm(app.look)} data-hero>
  <h1 id="status-title" class="display d3" data-testid="status-headline" data-clear>{paired ? tr('One more thing: a folder') : tr('Connect your browser')}</h1>
  <p class="lg lead" data-clear>{tr('Then ChatGPT, Gemini and other web chats can work on your files here and run programs for you.')}</p>
</div>

{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="setup-error" />{/if}

<ol class="steps" data-testid="setup">
  <li data-done={paired} data-testid="setup-extension">
    <span class="n display">{#if paired}<Glyph name="done" size={24} />{:else}1{/if}</span>
    <div class="what">
      <h2 class="strong lg">{tr('Add the extension to your browser')}</h2>
      {#if !paired && app.extensionProblem !== null}<p class="sm" data-testid="extension-problem">{say(app.extensionProblem)}</p>{/if}
      {#if !paired && app.extensionFolder !== null}
        <ExtensionFolder {app} folder={app.extensionFolder} />
        <details class="sm">
          <summary data-testid="setup-firefox">{tr('Using Firefox?')}</summary>
          <p class="muted">{tr('Firefox: open the .xpi file with Firefox and press Add.')}</p>
          <div class="row">
            <button type="button" class="btn btn-outline" data-testid="setup-get" onclick={() => void getIt()}>{tr('Get the extension')}</button>
          </div>
        </details>
      {:else if !paired}
        <div class="row">
          <button type="button" class="btn btn-ink" data-testid="setup-get" onclick={() => void getIt()}>{tr('Get the extension')}</button>
        </div>
        <details class="sm">
          <summary data-testid="setup-how">{tr('How to add it')}</summary>
          <ol class="how muted">
            <li>{tr('Chrome, Edge, Brave: unpack the file for them into a folder that stays.')}</li>
            <li>{tr('Open the extensions page of the browser and turn on Developer mode.')}</li>
            <li>{tr('Press Load unpacked and choose that folder.')}</li>
            <li>{tr('Firefox: open the .xpi file with Firefox and press Add.')}</li>
          </ol>
        </details>
      {/if}
    </div>
  </li>
  <li data-done={paired} data-testid="setup-code-step">
    <span class="n display">{#if paired}<Glyph name="done" size={24} />{:else}2{/if}</span>
    <div class="what">
      <h2 class="strong lg">{paired ? (app.status?.connected ? tr('Connected') : tr('Paired. Open that browser to connect.')) : tr('Type this code there')}</h2>
      {#if !paired}
        <PairingCode {app} />
        <p class="sm muted">{tr('Its page opens by itself. If not, open Galamay in the side panel of the browser.')}</p>
      {/if}
    </div>
  </li>
  <li data-done={folder !== null} data-testid="setup-folder">
    <span class="n display">{#if folder}<Glyph name="done" size={24} />{:else}3{/if}</span>
    <div class="what">
      <h2 class="strong lg">{tr('A folder to work in')}</h2>
      {#if folder}
        <PathText value={folder.path} />
      {:else if paired}
        <div class="row"><button type="button" class="btn btn-ink" data-testid="setup-choose" disabled={app.busy.has('folders')} onclick={() => void choose()}>{tr('Choose a folder')}</button></div>
      {:else}
        <p class="sm muted">{tr('Galamay makes one for you, and you can add your own.')}</p>
      {/if}
    </div>
  </li>
</ol>

{#if app.mode !== null}
  <p class="sm honest" data-testid="setup-mode">
    {#if app.mode === 'bypass'}
      <span>{tr('The AI then works without asking you first. File changes can be undone. Commands cannot, and they reach the whole computer.')}</span>
      <button type="button" class="text-btn sm" data-testid="setup-ask" disabled={app.busy.has('mode')} onclick={() => void setMode('manual')}>{tr('Ask me first')}</button>
    {:else}
      <span>{modeInfo(app.mode).short}</span>
      <button type="button" class="text-btn sm" data-testid="setup-open" disabled={app.busy.has('mode')} onclick={() => void setMode('bypass')}>{tr('Let it work without asking')}</button>
    {/if}
  </p>
{/if}

<style>
  .hero {
    display: grid;
    align-content: start;
    gap: var(--gm-space-3);
  }

  .hero.arm {
    min-height: 236px;
    padding-right: min(304px, 54%);
  }

  /* No room beside the words: the arm stays away, and the words take the width. */
  @media (max-width: 900px) {
    .hero.arm {
      min-height: 0;
      padding-right: 0;
    }
  }

  .hero h1 {
    max-width: 12em;
  }

  .lead {
    max-width: 26em;
    color: var(--gm-text-muted);
  }

  .steps {
    list-style: none;
    margin: 0;
    padding: 0;
    max-width: 760px;
  }

  .steps > li {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr);
    padding: var(--gm-space-5) 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .steps > li:last-child {
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .n {
    font-size: 26px;
    line-height: var(--gm-leading-lg);
    color: var(--gm-accent);
  }

  li[data-done='true'] .n {
    color: var(--gm-status-done-fg);
  }

  h2 {
    margin: 0;
  }

  .what {
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-4);
  }

  summary {
    display: inline-flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .how {
    margin: 0;
    padding-left: 1.3em;
    display: grid;
    gap: var(--gm-space-2);
  }

  .honest {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-4);
    max-width: 760px;
    color: var(--gm-text-muted);
  }
</style>

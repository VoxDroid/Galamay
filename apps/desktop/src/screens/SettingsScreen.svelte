<script lang="ts">
  // Settings: the six rows, and the pages General, Permissions and Advanced
  // behind three of them. Browser, Help and About have their own screens.
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import { SETTINGS_PLACES } from '../lib/places.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import GeneralSettings from './GeneralSettings.svelte';
  import PermissionSettings from './PermissionSettings.svelte';
  import AdvancedSettings from './AdvancedSettings.svelte';
  import { tr } from '../generated/i18n/tr.ts';

  let { app, go, part }: { app: AppState; go?: (s: Screen) => void; part: Screen } = $props();

  const title = $derived(SETTINGS_PLACES.find((p) => p.id === part)?.label ?? tr('Settings'));
</script>

<section aria-labelledby="settings-title" class="screen" data-testid="settings">
  <h1 id="settings-title" class="display d2">{title}</h1>

  {#if part === 'general'}
    <GeneralSettings {app} />
  {:else if part === 'privacy'}
    <PermissionSettings {app} />
  {:else if part === 'developers'}
    <AdvancedSettings {app} />
  {:else}
    <ul class="places">
      {#each SETTINGS_PLACES as p (p.id)}
        <li>
          <button type="button" class="place-row row-btn" data-testid={`tab-${p.id}`} onclick={() => go?.(p.id)}>
            <Glyph name={p.glyph} size={24} />
            <span class="words"><span class="strong">{p.label}</span> <span class="muted sm">{p.detail}</span></span>
            <span class="chev muted"><Glyph name="expand" size={16} /></span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .places {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .place-row {
    display: flex;
    align-items: center;
    gap: var(--gm-space-5);
    width: 100%;
    min-height: 64px;
    padding: var(--gm-space-3);
    border: 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
    background: none;
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--gm-dur-tap) var(--gm-ease-reach),
      padding-left var(--gm-dur-reach) var(--gm-ease-reach);
  }

  .place-row:hover {
    background: var(--gm-sunk);
    padding-left: var(--gm-space-5);
  }

  .words {
    display: grid;
    flex: 1;
    min-width: 0;
  }

  .chev {
    display: grid;
    transform: rotate(-90deg);
  }

  /* What the settings pages share. */
  .screen :global(fieldset.boxes),
  .screen :global(fieldset.choices) {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
    min-width: 0;
  }

  .screen :global(fieldset.boxes > legend),
  .screen :global(fieldset.choices > legend) {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .screen :global(label.box) {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .screen :global(label.box > span) {
    display: grid;
  }

  .screen :global(label.choice) {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3) var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    cursor: pointer;
  }

  .screen :global(label.choice:has(input:checked)) {
    background: var(--gm-sunk);
    border-color: var(--gm-keyline);
  }

  .screen :global(dl.facts) {
    margin: 0;
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .screen :global(dl.facts > div) {
    display: grid;
    grid-template-columns: 160px minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .screen :global(dl.facts dt),
  .screen :global(dl.facts dd) {
    margin: 0;
    min-width: 0;
  }
</style>

<script lang="ts">
  // How the window looks. Every choice is applied at once, so the window
  // itself is the preview, and it is kept for the next start.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { Look } from '../lib/types.ts';
  import { SPACINGS, STYLES, TEXT_SIZES, THEMES } from '../lib/look.ts';
  import Alert from '../lib/components/Alert.svelte';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  const GROUPS = [
    { key: 'style', title: 'Movement', choices: STYLES },
    { key: 'text', title: 'Text size', choices: TEXT_SIZES },
    { key: 'theme', title: 'Colours', choices: THEMES },
    { key: 'spacing', title: 'Spacing', choices: SPACINGS },
  ] as const;

  async function pick(change: Partial<Look>): Promise<void> {
    const r = await app.setLook(change);
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }
</script>

<section aria-labelledby="look-title" class="screen" data-testid="look">
  <h1 id="look-title" class="display d2">Look</h1>
  {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="look-error" />{/if}
  {#each GROUPS as g (g.key)}
    <fieldset>
      <legend class="display d1">{g.title}</legend>
      <div class="cards">
        {#each g.choices as c (c.value)}
          <label class="pick">
            <input
              type="radio"
              name={`look-${g.key}`}
              value={c.value}
              checked={app.look[g.key] === c.value}
              data-testid={`look-${g.key}-${c.value}`}
              onchange={() => void pick({ [g.key]: c.value })}
            />
            <span class="body">
              <span class="strong">{c.label}</span>
              <span class="muted sm">{c.detail}</span>
            </span>
          </label>
        {/each}
      </div>
    </fieldset>
  {/each}
  <p class="muted sm">When your system is set to show no animations, nothing moves here either.</p>
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-6);
  }

  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    min-width: 0;
  }

  legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: var(--gm-space-4);
  }

  .pick {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-4);
    padding: var(--gm-space-4) var(--gm-space-5);
    background: var(--gm-surface);
    border: var(--gm-border-key) solid var(--gm-line);
    border-radius: var(--gm-radius-md);
    cursor: pointer;
    transition:
      border-color var(--gm-dur-tap) var(--gm-ease-reach),
      background-color var(--gm-dur-tap) var(--gm-ease-reach);
  }

  .pick:hover {
    border-color: var(--gm-line-strong);
  }

  .pick:has(input:checked) {
    background: var(--gm-sunk);
    border-color: var(--gm-keyline);
  }

  .pick:has(input:focus-visible) {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .body {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }
</style>

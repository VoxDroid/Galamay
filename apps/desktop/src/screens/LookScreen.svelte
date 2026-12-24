<script lang="ts">
  // How the window looks. Every choice is applied at once, so the window
  // itself is the preview, and it is kept for the next start.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { Look } from '../lib/types.ts';
  import { SPACINGS, STYLES, TEXT_SIZES, THEMES } from '../lib/look.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { LANGUAGES } from '../generated/i18n/languages.ts';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  const GROUPS = [
    { key: 'style', title: tr('Movement'), choices: STYLES },
    { key: 'text', title: tr('Text size'), choices: TEXT_SIZES },
    { key: 'theme', title: tr('Colours'), choices: THEMES },
    { key: 'spacing', title: tr('Spacing'), choices: SPACINGS },
  ] as const;

  async function speak(e: Event & { currentTarget: HTMLSelectElement }): Promise<void> {
    const box = e.currentTarget;
    const r = await app.setLanguage(box.value === '' ? null : box.value);
    if (r.ok) return;
    box.value = app.language ?? '';
    error = r.error.code === 'busy' ? null : r.error.message;
  }

  async function pick(change: Partial<Look>): Promise<void> {
    const r = await app.setLook(change);
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }
</script>

<section aria-labelledby="look-title" class="screen" data-testid="look">
  <h1 id="look-title" class="display d2">{tr('Look')}</h1>
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="look-error" />{/if}
  <section class="language" aria-labelledby="language-title">
    <h2 id="language-title" class="display d1">{tr('Language')}</h2>
    <span class="select"
      ><select data-testid="language" aria-labelledby="language-title" disabled={app.busy.has('language')} onchange={speak}>
        <option value="" selected={app.language === null}>{tr('Same as your system')}</option>
        {#each LANGUAGES as l (l.code)}
          <option {...{ value: l.code }} lang={l.code} selected={app.language === l.code}>{l.name}</option>
        {/each}
      </select></span
    >
    <p class="muted sm">
      {tr('The window opens again in the language you pick, and the browser side panel follows. The AI always gets its instructions in English, so nothing changes in how it works.')}
    </p>
    <p class="muted sm">{tr('The translations were made by a computer. If something reads wrong, the English text is the one that counts.')}</p>
  </section>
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
  <p class="muted sm">{tr('When your system is set to show no animations, nothing moves here either.')}</p>
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-6);
  }

  .language {
    display: grid;
    justify-items: start;
    gap: var(--gm-space-3);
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

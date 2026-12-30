<script lang="ts">
  // The language and how the window looks, on Settings, General. Every choice
  // is applied at once, so the window itself is the preview, and it is kept
  // for the next start.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { Look } from '../lib/types.ts';
  import { SPACINGS, STYLES, TEXT_SIZES, THEMES } from '../lib/look.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { LANGUAGES } from '../generated/i18n/languages.ts';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  const GROUPS = [
    { key: 'theme', title: tr('Colours'), choices: THEMES },
    { key: 'text', title: tr('Text size'), choices: TEXT_SIZES },
    { key: 'spacing', title: tr('Spacing'), choices: SPACINGS },
    { key: 'style', title: tr('Movement'), choices: STYLES },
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

<div class="look" data-testid="look">
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="look-error" />{/if}
  <div class="line">
    <h2 id="language-title" class="strong">{tr('Language')}</h2>
    <span class="select"
      ><select data-testid="language" aria-labelledby="language-title" disabled={app.busy.has('language')} onchange={speak}>
        <option value="" selected={app.language === null}>{tr('Same as your system')}</option>
        {#each LANGUAGES as l (l.code)}
          <option {...{ value: l.code }} lang={l.code} selected={app.language === l.code}>{l.name}</option>
        {/each}
      </select></span
    >
  </div>
  <p class="muted sm">{tr('The translations were made by a computer. If something reads wrong, the English text counts.')}</p>
  {#each GROUPS as g (g.key)}
    <fieldset>
      <legend class="strong">{g.title}</legend>
      <div class="picks">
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
            <span>{c.label}</span>
          </label>
        {/each}
      </div>
    </fieldset>
  {/each}
  <!-- Only the movement needs saying: the other choices are seen at once. -->
  <p class="muted sm" data-testid="movement-detail">{STYLES.find((c) => c.value === app.look.style)?.detail}</p>
</div>

<style>
  .look {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  h2 {
    margin: 0;
    font-size: var(--gm-size-md);
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-4);
  }

  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    min-width: 0;
  }

  legend {
    padding: 0;
    margin-bottom: var(--gm-space-2);
  }

  .picks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }

  .pick {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-height: var(--gm-hit-min);
    padding: var(--gm-space-2) var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    cursor: pointer;
  }

  .pick:has(input:checked) {
    background: var(--gm-sunk);
    border-color: var(--gm-keyline);
  }

  .pick:has(input:focus-visible) {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }
</style>

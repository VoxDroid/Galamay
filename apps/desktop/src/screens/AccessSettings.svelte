<script lang="ts">
  // The user's choices about access and result size: the level of chats that
  // have none of their own, and how long one result may be for each site.
  // Both are kept by the engine; nothing in a chat can change them.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { AccessLevel, SiteSize } from '../lib/types.ts';
  import { ACCESS_LEVELS, ACCESS_WORDS, accessLabel } from '../lib/access.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);
  const running = $derived(app.status !== null);
  const level = $derived(app.defaultAccess);

  async function changeDefault(e: Event): Promise<void> {
    const select = e.currentTarget as HTMLSelectElement;
    const r = await app.setDefaultAccess(select.value as AccessLevel);
    error = r.ok ? null : r.error.message;
    select.value = app.defaultAccess;
  }

  async function changeSize(e: Event, site: SiteSize): Promise<void> {
    const input = e.currentTarget as HTMLInputElement;
    const n = Number(input.value);
    if (!Number.isInteger(n) || n < site.min_chars || n > site.max_chars) {
      error = tr('Type a whole number from {min} to {max}.', { min: String(site.min_chars), max: String(site.max_chars) });
      input.value = String(site.result_chars);
      return;
    }
    const r = await app.setSiteResultChars(site.site, n);
    error = r.ok ? null : r.error.message;
    input.value = String(app.siteSizes.find((s) => s.site === site.site)?.result_chars ?? site.result_chars);
  }

  async function reset(site: SiteSize): Promise<void> {
    const r = await app.setSiteResultChars(site.site, null);
    error = r.ok ? null : r.error.message;
  }
</script>

<h2 class="display d1 sub">{ACCESS_WORDS.legend}</h2>
<div class="block" data-testid="access-settings">
  <label class="field">
    <span class="strong">{ACCESS_WORDS.defaultLabel}</span>
    <span class="select"
      ><select data-testid="default-access" disabled={!running || app.busy.has('access:default')} onchange={changeDefault}>
        {#each ACCESS_LEVELS as l (l.value)}
          <option {...{ value: l.value }} selected={l.value === level}>{l.label}</option>
        {/each}
      </select></span
    >
  </label>
  <p class="muted sm" data-testid="default-access-detail">
    {accessLabel(level)}: {ACCESS_LEVELS.find((l) => l.value === level)?.detail}
  </p>
  <p class="muted sm">{ACCESS_WORDS.defaultHelp}</p>

  <h3 class="strong sites-head">{tr('Result size per site')}</h3>
  <p class="muted sm">{ACCESS_WORDS.sitesLead}</p>
  {#if app.siteSizes.length === 0}
    <p class="muted sm">{ACCESS_WORDS.noEngine}</p>
  {:else}
    <ul class="sites" data-testid="site-sizes">
      {#each app.siteSizes as s (s.site)}
        <li data-testid="site-size" data-site={s.site}>
          <label class="size">
            <span class="name">{s.name}</span>
            <input
              type="number"
              min={s.min_chars}
              max={s.max_chars}
              step="100"
              inputmode="numeric"
              value={s.result_chars}
              disabled={app.busy.has(`site:${s.site}`)}
              data-testid="site-size-input"
              onchange={(e) => void changeSize(e, s)}
            />
            <span class="muted sm">{tr('characters')}</span>
          </label>
          {#if s.changed}
            <button type="button" class="text-btn sm" data-testid="site-size-reset" onclick={() => void reset(s)}
              >{tr('Use {default_chars}', { default_chars: String(s.default_chars) })}</button
            >
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="access-error" />{/if}

<style>
  .sub {
    margin-top: var(--gm-space-4);
  }

  .block {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
    margin-top: var(--gm-space-4);
  }

  .field {
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
    flex-wrap: wrap;
  }

  .sites-head {
    margin: var(--gm-space-3) 0 0;
  }

  .sites {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .sites li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-4);
    padding: var(--gm-space-2) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .size {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .name {
    width: 140px;
  }

  input[type='number'] {
    font: inherit;
    font-family: var(--gm-font-mono);
    font-size: var(--gm-size-mono);
    color: var(--gm-text);
    background: var(--gm-sunk);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    min-height: var(--gm-hit-min);
    padding: var(--gm-space-2) var(--gm-space-3);
    width: 7em;
  }
</style>

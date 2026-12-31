<script lang="ts">
  // How long one result typed into a chat may be, for each site. Kept by the
  // engine; nothing in a chat can change it.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { SiteSize } from '../lib/types.ts';
  import { ACCESS_WORDS } from '../lib/access.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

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

<div class="block">
  <h3 class="strong">{tr('Result size per site')}</h3>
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
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="access-error" />{/if}
</div>

<style>
  .block {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  h3 {
    margin: 0;
    font-size: var(--gm-size-md);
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
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-4);
    padding: var(--gm-space-2) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .size {
    display: flex;
    flex-wrap: wrap;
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

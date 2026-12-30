<script lang="ts">
  // The level of chats that have none of their own. Kept by the engine;
  // nothing in a chat can change it.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { AccessLevel } from '../lib/types.ts';
  import { ACCESS_LEVELS, ACCESS_WORDS, accessLabel } from '../lib/access.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { say } from '../generated/i18n/tr.ts';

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
</script>

<section class="block" data-testid="access-settings">
  <h2 class="display d1">{ACCESS_WORDS.legend}</h2>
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
</section>
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="access-error" />{/if}

<style>
  .block {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
  }

  .field {
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
    flex-wrap: wrap;
  }
</style>

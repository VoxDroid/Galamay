<script lang="ts">
  // Settings, "Extra tools": the optional tool groups. Every one starts off.
  // Only this window can turn one on; the AI and the control server cannot.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ExtraTools } from '../lib/types.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { EXTRA_TOOL_WORDS } from '../lib/text.ts';
  import { say } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  async function change(e: Event, key: keyof ExtraTools): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    error = null;
    const r = await app.setExtraTools({ [key]: box.checked });
    box.checked = app.extraTools?.[key] ?? false;
    if (!r.ok) error = r.error.message;
  }
</script>

<fieldset class="boxes" disabled={app.busy.has('extra-tools') || !app.extraTools} data-testid="extra-tools-settings">
  <legend class="display d1">{EXTRA_TOOL_WORDS.legend}</legend>
  <p class="muted sm" data-testid="extra-tools-intro">{EXTRA_TOOL_WORDS.intro}</p>
  {#each EXTRA_TOOL_WORDS.groups as g (g.key)}
    <label class="box">
      <input
        type="checkbox"
        data-testid={`extra-${g.key}`}
        checked={app.extraTools?.[g.key] ?? false}
        onchange={(e) => void change(e, g.key)}
      />
      <span>
        <span class="strong">{g.label}</span>
        <span class="muted" data-testid={`extra-${g.key}-help`}>{g.help}</span>
      </span>
    </label>
  {/each}
</fieldset>
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="extra-tools-error" />{/if}

<style>
  .boxes {
    border: 0;
    margin: var(--gm-space-4) 0 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  .boxes legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .box {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .box > span {
    display: grid;
  }
</style>

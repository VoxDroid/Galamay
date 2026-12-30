<script lang="ts">
  // Settings, Advanced: whether the AI is given the instruction
  // files of the user's folders at the start of a chat, and the user-wide
  // instructions kept in Galamay's own folder. The files are read as text and
  // never run.
  import type { AppState } from '../lib/state.svelte.ts';
  import Alert from '../lib/components/Alert.svelte';
  import { INSTRUCTION_WORDS } from '../lib/text.ts';
  import { onMount } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  /** `onown`: whether the user's own instructions hold anything, once they are read or saved. */
  let { app, onown }: { app: AppState; onown?: (has: boolean) => void } = $props();

  const settings = $derived(app.workstyleSettings);
  const busy = $derived(app.busy.has('workstyle'));
  const saving = $derived(app.busy.has('user-instructions'));
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  /** What the text area holds, and what was last saved or read. */
  let text = $state('');
  let saved = $state('');
  let loaded = $state(false);

  onMount(() => {
    void load();
  });

  async function load(): Promise<void> {
    const r = await app.readUserInstructions();
    if (r.ok) {
      text = r.text;
      saved = r.text;
      loaded = true;
      onown?.(r.text.trim() !== '');
    } else {
      error = r.error.message;
    }
  }

  async function change(e: Event): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    error = null;
    const r = await app.setWorkstyleSettings({ project_instructions: box.checked });
    box.checked = app.workstyleSettings?.project_instructions ?? true;
    if (!r.ok) error = r.error.message;
  }

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    error = null;
    note = null;
    const r = await app.saveUserInstructions(text);
    if (r.ok) {
      saved = text;
      onown?.(text.trim() !== '');
      note = INSTRUCTION_WORDS.saved;
    } else {
      error = r.error.message;
    }
  }

  async function openFile(): Promise<void> {
    error = null;
    note = null;
    const r = await app.openUserInstructions();
    if (!r.ok) {
      error = r.error.message;
      return;
    }
    note = INSTRUCTION_WORDS.opened;
  }
</script>

<fieldset class="boxes" disabled={busy || settings === null} data-testid="instruction-settings">
  <legend class="strong">{INSTRUCTION_WORDS.legend}</legend>
  <label class="box">
    <input type="checkbox" data-testid="project-instructions" checked={settings?.project_instructions ?? true} onchange={(e) => void change(e)} />
    <span>
      <span class="strong">{INSTRUCTION_WORDS.label}</span>
      <span class="muted" data-testid="project-instructions-help">{INSTRUCTION_WORDS.help}</span>
    </span>
  </label>
</fieldset>
<form class="user" novalidate onsubmit={(e) => void save(e)} data-testid="user-instructions">
  <label
    ><span class="strong">{INSTRUCTION_WORDS.userLabel}</span>
    <textarea rows="6" bind:value={text} data-testid="user-instructions-text" disabled={!loaded || saving}></textarea></label
  >
  <p class="sm muted">{INSTRUCTION_WORDS.userHelp}</p>
  <div class="actions">
    <button type="submit" class="btn btn-ink" data-testid="user-instructions-save" disabled={!loaded || saving || text === saved}>{tr('Save')}</button>
    <button type="button" class="btn btn-outline" data-testid="user-instructions-open" disabled={saving} onclick={() => void openFile()}>{tr('Open file')}</button>
  </div>
</form>
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="instruction-error" />{/if}
{#if note && !error}<Alert kind="done" text={note} ondismiss={() => (note = null)} testid="instruction-note" />{/if}

<style>
  .boxes {
    border: 0;
    margin: 0;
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

  .user {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  .user label {
    display: grid;
    gap: var(--gm-space-1);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }
</style>

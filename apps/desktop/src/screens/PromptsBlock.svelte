<script lang="ts">
  // The prompt library: texts the user sends to an AI again and again. They
  // are kept here; in a chat one is called by /name at the start of a
  // message, or put into the message box from the side panel.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { SavedPrompt } from '../lib/types.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { PROMPT_WORDS } from '../lib/text.ts';
  import { onMount, tick } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);
  /** What the form changes: a prompt's old name, or null for a new one; undefined while it is closed. */
  let editing = $state<string | null | undefined>(undefined);
  let name = $state('');
  let text = $state('');
  /** The prompt "Delete" was pressed on once. */
  let deleting = $state<string | null>(null);
  let nameField = $state<HTMLInputElement | null>(null);

  const prompts = $derived(app.prompts ?? []);
  const busy = $derived(app.busy.has('prompts'));

  onMount(() => {
    void app.loadPrompts();
  });

  async function edit(p: SavedPrompt | null): Promise<void> {
    error = null;
    deleting = null;
    editing = p?.name ?? null;
    name = p?.name ?? '';
    text = p?.text ?? '';
    await tick();
    nameField?.focus();
  }

  async function keep(list: SavedPrompt[]): Promise<boolean> {
    error = null;
    const r = await app.setPrompts(list);
    if (!r.ok) error = r.error.message;
    return r.ok;
  }

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const next = { name: name.trim().replace(/^\//, '').toLowerCase(), text: text.replace(/\r\n?/g, '\n').trimEnd() };
    const old = editing ?? null;
    const list = old === null ? [...prompts, next] : prompts.map((p) => (p.name === old ? next : p));
    if (await keep(list)) editing = undefined;
  }

  async function remove(p: SavedPrompt): Promise<void> {
    if (deleting !== p.name) {
      deleting = p.name;
      return;
    }
    if (await keep(prompts.filter((x) => x.name !== p.name))) {
      deleting = null;
      if (editing === p.name) editing = undefined;
    }
  }
</script>

<section aria-labelledby="prompts-title" class="block" data-testid="prompts">
  <h2 id="prompts-title" class="display d1">{PROMPT_WORDS.title}</h2>
  <p class="explain">{PROMPT_WORDS.explain}</p>
  {#if app.promptsError}<Alert kind="failed" text={say(app.promptsError)} testid="prompts-load-error" />{/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="prompts-error" />{/if}

  {#if app.prompts !== null && prompts.length === 0}
    <p class="muted" data-testid="prompts-empty">{PROMPT_WORDS.none}</p>
  {:else}
    <ul class="list">
      {#each prompts as p (p.name)}
        <li class="card prompt" data-testid="prompt-row" data-name={p.name}>
          <div class="words">
            <span class="mono strong">{`/${p.name}`}</span>
            <span class="sm text"><SafeText value={p.text} max={260} /></span>
          </div>
          <div class="actions">
            <button type="button" class="text-btn sm" data-testid="prompt-edit" aria-label={tr('Edit {name}', { name: p.name })} disabled={busy} onclick={() => void edit(p)}>{tr('Edit')}</button>
            <button type="button" class="text-btn sm" data-testid="prompt-delete" aria-label={deleting === p.name ? `${PROMPT_WORDS.sure} ${p.name}` : tr('Delete {name}', { name: p.name })} disabled={busy} onclick={() => void remove(p)}
              >{deleting === p.name ? PROMPT_WORDS.sure : tr('Delete')}</button
            >
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if editing === undefined}
    <div><button type="button" class="btn btn-outline" data-testid="prompt-add" disabled={app.prompts === null || busy} onclick={() => void edit(null)}>{tr('Add a prompt')}</button></div>
  {:else}
    <form class="card form" novalidate onsubmit={(e) => void save(e)} data-testid="prompt-form">
      <label>
        <span class="strong">{PROMPT_WORDS.name}</span>
        <input type="text" maxlength="33" autocomplete="off" spellcheck="false" bind:this={nameField} bind:value={name} data-testid="prompt-name" />
        <span class="sm muted">{PROMPT_WORDS.nameHelp}</span>
      </label>
      <label>
        <span class="strong">{PROMPT_WORDS.text}</span>
        <textarea rows="7" bind:value={text} data-testid="prompt-text"></textarea>
        <span class="sm muted">{PROMPT_WORDS.textHelp}</span>
      </label>
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="prompt-save" disabled={busy || name.trim() === '' || text.trim() === ''}>{tr('Save')}</button>
        <button type="button" class="btn btn-outline" data-cancel data-testid="prompt-cancel" onclick={() => (editing = undefined)}>{tr('Cancel')}</button>
      </div>
    </form>
  {/if}
</section>

<style>
  .block {
    display: grid;
    gap: var(--gm-space-4);
  }

  .explain {
    max-width: 760px;
  }

  .list {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .prompt {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--gm-space-4);
  }

  .words {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .text {
    white-space: pre-line;
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-4);
  }

  .form,
  .form label {
    display: grid;
  }

  .form {
    gap: var(--gm-space-4);
    max-width: 760px;
  }

  .form label {
    gap: var(--gm-space-1);
  }

  .form input {
    max-width: 320px;
  }
</style>

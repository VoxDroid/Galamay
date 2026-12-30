<script lang="ts">
  // The user's roles: an access level, the tools that are off and a few words
  // for the AI under one name. Made here; given to a chat on Home, under Chats.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { AccessLevel, Role, ToolGroup } from '../lib/types.ts';
  import { ACCESS_LEVELS, TOOL_GROUPS, accessLabel, toolsLine } from '../lib/access.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { ROLE_WORDS } from '../lib/text.ts';
  import { onMount, tick } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);
  /** What the form changes: a role's old name, or null for a new one; undefined while it is closed. */
  let editing = $state<string | null | undefined>(undefined);
  let name = $state('');
  let words = $state('');
  let access = $state<AccessLevel>('read_only');
  let off = $state<ToolGroup[]>([]);
  /** The role "Delete" was pressed on once. */
  let deleting = $state<string | null>(null);
  let nameField = $state<HTMLInputElement | null>(null);

  const roles = $derived(app.roles ?? []);
  const busy = $derived(app.busy.has('roles'));

  onMount(() => {
    void app.loadRoles();
  });

  async function edit(r: Role | null): Promise<void> {
    error = null;
    deleting = null;
    editing = r?.name ?? null;
    name = r?.name ?? '';
    words = r?.words ?? '';
    access = r?.access ?? 'read_only';
    off = [...(r?.off ?? [])];
    await tick();
    nameField?.focus();
  }

  function group(g: ToolGroup, on: boolean): void {
    off = TOOL_GROUPS.map((x) => x.value).filter((x) => (x === g ? !on : off.includes(x)));
  }

  async function keep(list: Role[]): Promise<boolean> {
    error = null;
    const r = await app.setRoles(list);
    if (!r.ok) error = r.error.message;
    return r.ok;
  }

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const next: Role = { name: name.trim(), words: words.replace(/\r\n?/g, '\n').trim(), access, off: [...off] };
    const old = editing ?? null;
    const list = old === null ? [...roles, next] : roles.map((r) => (r.name === old ? next : r));
    if (await keep(list)) editing = undefined;
  }

  async function remove(r: Role): Promise<void> {
    if (deleting !== r.name) {
      deleting = r.name;
      return;
    }
    if (await keep(roles.filter((x) => x.name !== r.name))) {
      deleting = null;
      if (editing === r.name) editing = undefined;
    }
  }
</script>

<section aria-labelledby="roles-title" class="block" data-testid="roles">
  <h2 id="roles-title" class="display d1">{ROLE_WORDS.title}</h2>
  <p class="explain">{ROLE_WORDS.explain}</p>
  {#if app.rolesError}<Alert kind="failed" text={say(app.rolesError)} testid="roles-load-error" />{/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="roles-error" />{/if}

  {#if app.roles !== null && roles.length === 0}
    <p class="muted" data-testid="roles-empty">{ROLE_WORDS.none}</p>
  {:else}
    <ul class="list">
      {#each roles as r (r.name)}
        <li class="card prompt" data-testid="role-row" data-name={r.name}>
          <div class="words">
            <span class="strong"><SafeText value={r.name} max={40} /></span>
            <span class="sm muted">{accessLabel(r.access)}. {toolsLine(r.off)}</span>
            {#if r.words !== ''}<span class="sm text"><SafeText value={r.words} max={260} /></span>{/if}
          </div>
          <div class="actions">
            <button type="button" class="text-btn sm" data-testid="role-edit" aria-label={tr('Edit {name}', { name: r.name })} disabled={busy} onclick={() => void edit(r)}>{tr('Edit')}</button>
            <button type="button" class="text-btn sm" data-testid="role-delete" aria-label={deleting === r.name ? `${ROLE_WORDS.sure} ${r.name}` : tr('Delete {name}', { name: r.name })} disabled={busy} onclick={() => void remove(r)}
              >{deleting === r.name ? ROLE_WORDS.sure : tr('Delete')}</button
            >
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if editing === undefined}
    <div><button type="button" class="btn btn-outline" data-testid="role-add" disabled={app.roles === null || busy} onclick={() => void edit(null)}>{tr('Add a role')}</button></div>
  {:else}
    <form class="card form" novalidate onsubmit={(e) => void save(e)} data-testid="role-form">
      <label>
        <span class="strong">{ROLE_WORDS.name}</span>
        <input type="text" maxlength="40" autocomplete="off" bind:this={nameField} bind:value={name} data-testid="role-name" />
        <span class="sm muted">{ROLE_WORDS.nameHelp}</span>
      </label>
      <label>
        <span class="strong">{ROLE_WORDS.access}</span>
        <span class="select"
          ><select bind:value={access} data-testid="role-access">
            {#each ACCESS_LEVELS as l (l.value)}
              <option {...{ value: l.value }}>{l.label}</option>
            {/each}
          </select></span
        >
        <span class="sm muted">{ACCESS_LEVELS.find((l) => l.value === access)?.detail}</span>
      </label>
      <fieldset>
        <legend class="strong">{ROLE_WORDS.tools}</legend>
        <p class="sm muted">{ROLE_WORDS.toolsHelp}</p>
        <div class="groups">
          {#each TOOL_GROUPS as g (g.value)}
            <label class="group">
              <input type="checkbox" data-testid={`role-tools-${g.value}`} checked={!off.includes(g.value)} onchange={(e) => group(g.value, e.currentTarget.checked)} />
              <span>{g.label}</span>
            </label>
          {/each}
        </div>
      </fieldset>
      <label>
        <span class="strong">{ROLE_WORDS.words}</span>
        <textarea rows="5" maxlength="1500" bind:value={words} data-testid="role-words"></textarea>
        <span class="sm muted">{ROLE_WORDS.wordsHelp}</span>
      </label>
      <p class="sm muted">{ROLE_WORDS.keeps}</p>
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="role-save" disabled={busy || name.trim() === ''}>{tr('Save')}</button>
        <button type="button" class="btn btn-outline" data-cancel data-testid="role-cancel" onclick={() => (editing = undefined)}>{tr('Cancel')}</button>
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

  .form input[type='text'],
  .select {
    max-width: 320px;
  }

  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }

  legend {
    padding: 0;
  }

  .groups {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 12rem), 1fr));
    gap: var(--gm-space-2) var(--gm-space-5);
  }

  .form .group {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-height: var(--gm-hit-min);
  }
</style>

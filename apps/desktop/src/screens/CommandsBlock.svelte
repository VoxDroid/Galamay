<script lang="ts">
  // The user's own commands: a program with its arguments and folder under a
  // name, which the AI may ask for by that name. It is approved and run like
  // any other command.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { SavedCommand } from '../lib/types.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { COMMAND_WORDS, commandLine, commandValues } from '../lib/text.ts';
  import { onMount, tick } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);
  /** What the form changes: a command's old name, or null for a new one; undefined while it is closed. */
  let editing = $state<string | null | undefined>(undefined);
  let form = $state({ name: '', description: '', program: '', args: '', cwd: '' });
  /** The command "Delete" was pressed on once. */
  let deleting = $state<string | null>(null);
  let nameField = $state<HTMLInputElement | null>(null);

  const commands = $derived(app.myCommands ?? []);
  const busy = $derived(app.busy.has('my-commands'));
  const folders = $derived(app.scopes.filter((s) => s.commands).map((s) => s.path));
  const values = $derived(commandValues(form.args.split('\n')));
  const ready = $derived([form.name, form.description, form.program, form.cwd].every((x) => x.trim() !== ''));

  onMount(() => {
    void app.loadMyCommands();
  });

  async function edit(c: SavedCommand | null): Promise<void> {
    error = null;
    deleting = null;
    editing = c?.name ?? null;
    form = {
      name: c?.name ?? '',
      description: c?.description ?? '',
      program: c?.program ?? '',
      args: c?.args.join('\n') ?? '',
      cwd: c?.cwd ?? folders[0] ?? '',
    };
    await tick();
    nameField?.focus();
  }

  async function keep(list: SavedCommand[]): Promise<boolean> {
    error = null;
    const r = await app.setMyCommands(list);
    if (!r.ok) error = r.error.message;
    return r.ok;
  }

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const next: SavedCommand = {
      name: form.name.trim().replace(/^my\./, '').toLowerCase(),
      description: form.description.trim(),
      program: form.program.trim(),
      args: form.args.split(/\r\n?|\n/).filter((a) => a !== ''),
      cwd: form.cwd.trim(),
    };
    const old = editing ?? null;
    const list = old === null ? [...commands, next] : commands.map((c) => (c.name === old ? next : c));
    if (await keep(list)) editing = undefined;
  }

  async function remove(c: SavedCommand): Promise<void> {
    if (deleting !== c.name) {
      deleting = c.name;
      return;
    }
    if (await keep(commands.filter((x) => x.name !== c.name))) {
      deleting = null;
      if (editing === c.name) editing = undefined;
    }
  }
</script>

<section aria-labelledby="my-commands-title" class="block" data-testid="my-commands">
  <h2 id="my-commands-title" class="display d1">{COMMAND_WORDS.title}</h2>
  <p class="explain">{COMMAND_WORDS.explain}</p>
  {#if app.myCommandsError}<Alert kind="failed" text={say(app.myCommandsError)} testid="my-commands-load-error" />{/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="my-commands-error" />{/if}
  {#if commands.length > 0 && folders.length === 0}<p class="sm muted" data-testid="my-commands-off">{COMMAND_WORDS.off}</p>{/if}

  {#if app.myCommands !== null && commands.length === 0 && editing === undefined}
    <p class="muted" data-testid="my-commands-empty">{COMMAND_WORDS.none}</p>
  {:else}
    <ul class="list">
      {#each commands as c (c.name)}
        <li class="card prompt" data-testid="my-command-row" data-name={c.name}>
          <div class="words">
            <!-- i18n: same -->
            <span class="mono strong">{`my.${c.name}`}</span>
            <span class="sm text"><SafeText value={c.description} max={200} /></span>
            <code class="mono sm text" data-testid="my-command-line"><SafeText value={commandLine(c)} max={260} /></code>
            <span class="sm muted text"><Tr text={'in {folder}'}>{#snippet folder()}<SafeText value={c.cwd} max={160} />{/snippet}</Tr></span>
          </div>
          <div class="actions">
            <button type="button" class="text-btn sm" data-testid="my-command-edit" aria-label={tr('Edit {name}', { name: c.name })} disabled={busy} onclick={() => void edit(c)}>{tr('Edit')}</button>
            <button type="button" class="text-btn sm" data-testid="my-command-delete" aria-label={deleting === c.name ? `${COMMAND_WORDS.sure} ${c.name}` : tr('Delete {name}', { name: c.name })} disabled={busy} onclick={() => void remove(c)}
              >{deleting === c.name ? COMMAND_WORDS.sure : tr('Delete')}</button
            >
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if editing === undefined}
    <div><button type="button" class="btn btn-outline" data-testid="my-command-add" disabled={app.myCommands === null || busy} onclick={() => void edit(null)}>{tr('Add a command')}</button></div>
  {:else}
    <form class="card form" novalidate onsubmit={(e) => void save(e)} data-testid="my-command-form">
      <label>
        <span class="strong">{tr('Name')}</span>
        <input type="text" maxlength="35" autocomplete="off" spellcheck="false" bind:this={nameField} bind:value={form.name} data-testid="my-command-name" />
        <span class="sm muted">{COMMAND_WORDS.nameHelp}</span>
      </label>
      <label>
        <span class="strong">{tr('What it does, for the AI')}</span>
        <input class="wide" type="text" maxlength="160" autocomplete="off" bind:value={form.description} data-testid="my-command-description" />
      </label>
      <label>
        <span class="strong">{tr('Program')}</span>
        <input class="wide" type="text" autocomplete="off" spellcheck="false" bind:value={form.program} data-testid="my-command-program" />
      </label>
      <label>
        <span class="strong">{tr('Arguments, one per line')}</span>
        <textarea rows="4" spellcheck="false" bind:value={form.args} data-testid="my-command-args"></textarea>
        <span class="sm muted">{COMMAND_WORDS.argsHelp}</span>
        {#if values.length > 0}<span class="sm" data-testid="my-command-values">{tr('The AI fills in: {values}.', { values: values.join(', ') })}</span>{/if}
      </label>
      <label>
        <span class="strong">{tr('Folder it runs in')}</span>
        <input class="wide" type="text" autocomplete="off" spellcheck="false" list="my-command-folders" bind:value={form.cwd} data-testid="my-command-cwd" />
        <span class="sm muted">{COMMAND_WORDS.folderHelp}</span>
      </label>
      <datalist id="my-command-folders">{#each folders as f (f)}<option {...{ value: f }}></option>{/each}</datalist>
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="my-command-save" disabled={busy || !ready}>{tr('Save')}</button>
        <button type="button" class="btn btn-outline" data-cancel data-testid="my-command-cancel" onclick={() => (editing = undefined)}>{tr('Cancel')}</button>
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

  .form input.wide {
    max-width: none;
  }
</style>

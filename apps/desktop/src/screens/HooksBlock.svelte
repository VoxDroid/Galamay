<script lang="ts">
  // The user's hooks: a program of theirs that runs before or after a tool.
  // Before a tool it can only stop the call, after it only add a note. Only
  // this screen makes or changes one.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { HookWhen, SavedHook } from '../lib/types.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { HOOK_WORDS, commandLine, hookLine } from '../lib/text.ts';
  import { onMount, tick } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);
  /** What the form changes: a hook's old name, or null for a new one; undefined while it is closed. */
  let editing = $state<string | null | undefined>(undefined);
  let form = $state<{ name: string; when: HookWhen; tools: string; folder: string; program: string; args: string; time: string }>({ name: '', when: 'before', tools: '', folder: '', program: '', args: '', time: '10' });
  /** The hook "Delete" was pressed on once. */
  let deleting = $state<string | null>(null);
  let nameField = $state<HTMLInputElement | null>(null);

  const hooks = $derived(app.hooks ?? []);
  const busy = $derived(app.busy.has('hooks'));
  const granted = $derived(app.scopes.map((s) => s.path));
  // A folder that is no longer granted stays to be seen in the form.
  const folders = $derived(form.folder !== '' && !granted.includes(form.folder) ? [...granted, form.folder] : granted);
  const ready = $derived([form.name, form.tools, form.program].every((x) => x.trim() !== ''));

  onMount(() => {
    void app.loadHooks();
  });

  const lines = (text: string): string[] => text.split(/\r\n?|\n/).filter((a) => a !== '');

  async function edit(h: SavedHook | null): Promise<void> {
    error = null;
    deleting = null;
    editing = h?.name ?? null;
    form = {
      name: h?.name ?? '',
      when: h?.when ?? 'before',
      tools: h?.tools.join('\n') ?? '',
      folder: h?.folder ?? '',
      program: h?.program ?? '',
      args: h?.args.join('\n') ?? '',
      time: String(h?.timeout_secs ?? 10),
    };
    await tick();
    nameField?.focus();
  }

  async function keep(list: SavedHook[]): Promise<boolean> {
    error = null;
    const r = await app.setHooks(list);
    if (!r.ok) error = r.error.message;
    return r.ok;
  }

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const time = form.time.trim() === '' ? 10 : Number(form.time);
    if (!Number.isInteger(time) || time < 1 || time > 60) {
      error = HOOK_WORDS.badTime;
      return;
    }
    const old = editing ?? null;
    const next: SavedHook = {
      name: form.name.trim().toLowerCase(),
      when: form.when,
      tools: form.tools.split(/[\s,]+/).filter((t) => t !== ''),
      folder: form.folder === '' ? null : form.folder,
      program: form.program.trim(),
      args: lines(form.args),
      timeout_secs: time,
      // A new hook is on; a change leaves the switch as it was.
      enabled: hooks.find((h) => h.name === old)?.enabled ?? true,
    };
    const list = old === null ? [...hooks, next] : hooks.map((h) => (h.name === old ? next : h));
    if (await keep(list)) editing = undefined;
  }

  async function turn(e: Event, hook: SavedHook): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    await keep(hooks.map((h) => (h.name === hook.name ? { ...h, enabled: box.checked } : h)));
    box.checked = app.hooks?.find((h) => h.name === hook.name)?.enabled ?? false;
  }

  async function move(hook: SavedHook, at: number, by: -1 | 1): Promise<void> {
    const list = hooks.filter((h) => h.name !== hook.name);
    list.splice(at + by, 0, hook);
    await keep(list);
  }

  async function remove(h: SavedHook): Promise<void> {
    if (deleting !== h.name) {
      deleting = h.name;
      return;
    }
    if (await keep(hooks.filter((x) => x.name !== h.name))) {
      deleting = null;
      if (editing === h.name) editing = undefined;
    }
  }
</script>

<section aria-labelledby="hooks-title" class="block" data-testid="hooks">
  <h2 id="hooks-title" class="display d1">{HOOK_WORDS.title}</h2>
  <p class="explain">{HOOK_WORDS.explain}</p>
  <p class="sm explain" data-testid="hooks-trust">{HOOK_WORDS.trust}</p>
  {#if app.hooksError}<Alert kind="failed" text={say(app.hooksError)} testid="hooks-load-error" />{/if}
  {#if app.hooksLost !== null}
    <Alert kind="failed" text={`${HOOK_WORDS.lost} ${app.hooksLost}`} testid="hooks-lost" />
    <div><button type="button" class="btn btn-outline" data-testid="hooks-go-on" disabled={busy} onclick={() => void keep([])}>{HOOK_WORDS.goOn}</button></div>
  {/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="hooks-error" />{/if}

  {#if app.hooks !== null && app.hooksLost === null && hooks.length === 0 && editing === undefined}
    <p class="muted" data-testid="hooks-empty">{HOOK_WORDS.none}</p>
  {:else}
    <ul class="list">
      {#each hooks as h, i (h.name)}
        <li class="card prompt" data-testid="hook-row" data-name={h.name}>
          <div class="words">
            <span class="mono strong">{h.name}</span>
            <span class="sm text" data-testid="hook-for"><SafeText value={hookLine(h)} max={300} /></span>
            <code class="mono sm text" data-testid="hook-command"><SafeText value={commandLine(h)} max={260} /></code>
            {#if h.folder}
              {@const only = h.folder}
              <span class="sm muted text"><Tr text={'only for {folder}'}>{#snippet folder()}<SafeText value={only} max={160} />{/snippet}</Tr></span>
            {/if}
          </div>
          <div class="actions">
            <label class="box sm">
              <input type="checkbox" data-testid="hook-on" aria-label={`${HOOK_WORDS.on}: ${h.name}`} checked={h.enabled} disabled={busy} onchange={(e) => void turn(e, h)} />
              <span>{HOOK_WORDS.on}</span>
            </label>
            <button type="button" class="text-btn sm" data-testid="hook-up" aria-label={tr('Move {name} up', { name: h.name })} disabled={busy || i === 0} onclick={() => void move(h, i, -1)}>{tr('Up')}</button>
            <button type="button" class="text-btn sm" data-testid="hook-down" aria-label={tr('Move {name} down', { name: h.name })} disabled={busy || i === hooks.length - 1} onclick={() => void move(h, i, 1)}>{tr('Down')}</button>
            <button type="button" class="text-btn sm" data-testid="hook-edit" aria-label={tr('Edit {name}', { name: h.name })} disabled={busy} onclick={() => void edit(h)}>{tr('Edit')}</button>
            <button type="button" class="text-btn sm" data-testid="hook-delete" aria-label={deleting === h.name ? `${HOOK_WORDS.sure} ${h.name}` : tr('Delete {name}', { name: h.name })} disabled={busy} onclick={() => void remove(h)}
              >{deleting === h.name ? HOOK_WORDS.sure : tr('Delete')}</button
            >
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if editing === undefined}
    <div><button type="button" class="btn btn-outline" data-testid="hook-add" disabled={app.hooks === null || busy} onclick={() => void edit(null)}>{tr('Add a hook')}</button></div>
  {:else}
    <form class="card form" novalidate onsubmit={(e) => void save(e)} data-testid="hook-form">
      <label>
        <span class="strong">{tr('Name')}</span>
        <input type="text" maxlength="32" autocomplete="off" spellcheck="false" bind:this={nameField} bind:value={form.name} data-testid="hook-name" />
        <span class="sm muted">{HOOK_WORDS.nameHelp}</span>
      </label>
      <label>
        <span class="strong">{tr('When it runs')}</span>
        <select bind:value={form.when} data-testid="hook-when">
          <option value="before">{HOOK_WORDS.before}</option>
          <option value="after">{HOOK_WORDS.after}</option>
        </select>
      </label>
      <label>
        <span class="strong">{tr('Tools, one per line')}</span>
        <textarea rows="3" spellcheck="false" bind:value={form.tools} data-testid="hook-tools"></textarea>
        <span class="sm muted">{HOOK_WORDS.toolsHelp}</span>
      </label>
      <label>
        <span class="strong">{tr('Only in a folder')}</span>
        <select bind:value={form.folder} data-testid="hook-folder">
          <option value="">{HOOK_WORDS.anyFolder}</option>
          {#each folders as f (f)}<option {...{ value: f }}>{f}</option>{/each}
        </select>
        <span class="sm muted">{HOOK_WORDS.folderHelp}</span>
      </label>
      <label>
        <span class="strong">{tr('Program')}</span>
        <input class="wide" type="text" autocomplete="off" spellcheck="false" bind:value={form.program} data-testid="hook-program" />
        <span class="sm muted">{HOOK_WORDS.programHelp}</span>
      </label>
      <label>
        <span class="strong">{tr('Arguments, one per line')}</span>
        <textarea rows="3" spellcheck="false" bind:value={form.args} data-testid="hook-args"></textarea>
        <span class="sm muted">{HOOK_WORDS.argsHelp}</span>
      </label>
      <label>
        <span class="strong">{tr('Time limit in seconds')}</span>
        <input type="text" inputmode="numeric" maxlength="3" autocomplete="off" bind:value={form.time} data-testid="hook-time" />
        <span class="sm muted">{HOOK_WORDS.timeHelp}</span>
      </label>
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="hook-save" disabled={busy || !ready}>{tr('Save')}</button>
        <button type="button" class="btn btn-outline" data-cancel data-testid="hook-cancel" onclick={() => (editing = undefined)}>{tr('Cancel')}</button>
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

  .box {
    display: flex;
    align-items: center;
    gap: var(--gm-space-2);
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

  .form input,
  .form select {
    max-width: 320px;
  }

  .form input.wide {
    max-width: none;
  }
</style>

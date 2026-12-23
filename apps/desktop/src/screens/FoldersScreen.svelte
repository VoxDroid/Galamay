<script lang="ts">
  // Granted folders: list them with their access, add one with the system
  // folder picker (or by typing its location), change or remove one.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { Access, ProcessInfo, ScopeView } from '../lib/types.ts';
  import { COMMAND_SENTENCE } from '../lib/approval.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import { refocus } from '../lib/focus.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { exampleFolder, nativePathsIn, when } from '../lib/text.ts';
  import { onMount } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  // A granted folder can be moved or deleted at any time; look again while
  // this screen is open.
  onMount(() => {
    app.invalidate('scopes');
    const id = setInterval(() => {
      app.invalidate('scopes');
    }, 4000);
    return () => clearInterval(id);
  });

  /** A folder chosen but not granted yet, and the access the user picked. */
  let pending = $state<{ path: string; access: Access | null } | null>(null);
  let typed = $state('');
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let widen = $state<string | null>(null);
  /** The folder whose removal is being asked about. */
  let removing = $state<string | null>(null);
  /** What removing it would change, in the engine's words. */
  let removal = $state<string | null>(null);

  /** The folder whose commands switch asks a question, and which question. */
  let commandsAsk = $state<{ path: string; turn: 'on' | 'off' } | null>(null);

  function slashed(p: string): string {
    return p.replaceAll('\\', '/').replace(/\/+$/, '').toLowerCase();
  }

  /** The AI's processes that run now with their folder inside this one. */
  function runningIn(folder: string): ProcessInfo[] {
    const f = slashed(folder);
    return app.runningProcesses.filter((p) => {
      const c = slashed(p.cwd);
      return c === f || c.startsWith(`${f}/`);
    });
  }

  function toggleCommands(s: ScopeView, e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    // The box shows what is in force until the answer.
    box.checked = s.commands;
    error = null;
    if (!s.commands) {
      commandsAsk = { path: s.path, turn: 'on' };
    } else if (runningIn(s.path).length > 0) {
      commandsAsk = { path: s.path, turn: 'off' };
    } else {
      void setCommands(s, false, false);
    }
  }

  async function setCommands(s: ScopeView, on: boolean, stopThem: boolean): Promise<void> {
    const them = stopThem ? runningIn(s.path) : [];
    const r = await app.setCommands(s.path, on);
    commandsAsk = null;
    refocus(() => rows[s.path]?.querySelector<HTMLElement>('[data-testid="commands-switch"]'));
    if (!r.ok) {
      error = r.error.message;
      return;
    }
    let left = 0;
    for (const p of them) {
      const stopped = await app.stopProcess(p.id);
      if (stopped.ok) continue;
      left += 1;
      error = stopped.error.message;
    }
    note = on
      ? tr('Commands are on in this folder. Each command still asks you first, except in Bypass or where one of your rules allows it.')
      : them.length > 0 && left === 0
        ? tr('Commands are off in this folder, and its processes were stopped.')
        : tr('Commands are off in this folder. Processes already running go on; stop them under Settings, Processes.');
  }

  async function askRemove(s: ScopeView): Promise<void> {
    error = null;
    const r = await app.folderRemoval(s.path);
    if (!r.ok) {
      error = r.error.message;
      return;
    }
    removal = r.message;
    removing = s.path;
  }
  let picking = $state(false);
  let pickButton = $state<HTMLButtonElement | null>(null);
  let panel = $state<HTMLDivElement | null>(null);
  const rows: Record<string, HTMLLIElement | undefined> = {};

  // The grant panel takes the focus on its first choice when it opens.
  $effect(() => {
    panel?.querySelector<HTMLInputElement>('input[type="radio"]')?.focus();
  });

  function closePanel(): void {
    pending = null;
    refocus(() => pickButton);
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || !pending || busy || !(e.target instanceof Node) || !panel?.contains(e.target)) return;
    e.preventDefault();
    closePanel();
  }

  const busy = $derived(app.busy.has('folders'));

  async function pick(): Promise<void> {
    if (picking) return;
    picking = true;
    error = null;
    const r = await app.pickFolder();
    picking = false;
    if (r.error) {
      if (r.error.code !== 'busy') error = r.error.message;
      return;
    }
    if (r.path) pending = { path: r.path, access: null };
  }

  function useTyped(e: SubmitEvent): void {
    e.preventDefault();
    const t = typed.trim();
    if (t === '') {
      error = tr('Type the location of a folder first, for example {folder}.', { folder: exampleFolder() });
      return;
    }
    error = null;
    pending = { path: t, access: null };
  }

  async function grant(): Promise<void> {
    if (!pending?.access) return;
    const { path, access } = pending;
    const r = await app.addFolder(path, access);
    if (r.ok) {
      note = access === 'read' ? tr('Folder granted, read only.') : tr('Folder granted, read and write.');
      pending = null;
      typed = '';
      error = null;
    } else {
      error = r.error.message;
    }
  }

  async function change(s: ScopeView, access: Access): Promise<void> {
    const r = await app.setFolderAccess(s.path, access);
    widen = null;
    if (r.ok) {
      error = null;
      note = access === 'read' ? tr('Changed to read only.') : tr('Changed to read and write.');
    } else {
      error = r.error.message;
    }
  }

  async function remove(s: ScopeView): Promise<void> {
    let report = '';
    const r = await app.removeFolder(s.path, (m) => (report = m));
    removing = null;
    if (r.ok) {
      error = null;
      note = report;
    } else {
      error = r.error.message;
    }
  }
</script>

<svelte:window {onkeydown} />

<section aria-labelledby="folders-title" class="screen">
  <h1 id="folders-title" class="display d2">{tr('Folders')}</h1>
  <div class="explain">
    <p class="lg">{tr('An AI chat can only see and change files inside the folders you grant here.')}</p>
    <dl class="kinds">
      <div>
        <dt class="strong">{tr('Read only')}</dt>
        <dd class="muted">{tr('It can list folders and read files. Nothing is changed.')}</dd>
      </div>
      <div>
        <dt class="strong">{tr('Read and write')}</dt>
        <dd class="muted">
          {tr("It can also create, copy, move and delete files. Each change asks you first, unless you allowed that kind of change for the rest of a task. Deleting and replacing files always asks. Deleted files go to Galamay's own trash, and changes can be undone from History.")}
        </dd>
      </div>
    </dl>
    <p class="muted sm">
      {tr("Some places stay blocked even inside a granted folder: SSH and cloud keys, files named .env, password and token files such as .npmrc and .git-credentials, browser profiles, and Galamay's own data folder. A whole drive cannot be granted.")}
    </p>
  </div>

  {#if error}<Alert kind="failed" text={nativePathsIn(say(error), [pending?.path, ...app.scopes.map((s) => s.path)])} ondismiss={() => (error = null)} testid="folders-error" />{/if}
  {#if note && !error}<Alert kind="done" text={say(note)} ondismiss={() => (note = null)} testid="folders-note" />{/if}

  {#if pending}
    <div class="grant raised reach" data-testid="grant-panel" bind:this={panel}>
      <p class="lg">{tr('Grant this folder to Galamay?')}</p>
      <PathText value={pending.path} raw />
      <fieldset class="choices">
        <legend class="strong">{tr('How much access?')}</legend>
        <label class="choice">
          <input type="radio" name="access" value="read" checked={pending.access === 'read'} onchange={() => pending && (pending.access = 'read')} />
          <span><span class="strong">{tr('Read only')}</span> <span class="muted">{tr('Look, never change.')}</span></span>
        </label>
        <label class="choice">
          <input
            type="radio"
            name="access"
            value="read_write"
            checked={pending.access === 'read_write'}
            onchange={() => pending && (pending.access = 'read_write')}
          />
          <span><span class="strong">{tr('Read and write')}</span> <span class="muted">{tr('Changes ask you first and can be undone.')}</span></span>
        </label>
      </fieldset>
      <div class="actions">
        <button type="button" class="btn btn-outline" data-testid="grant-cancel" onclick={closePanel}>{tr('Cancel')}</button>
        <button
          type="button"
          class="btn btn-ink"
          data-testid="grant"
          disabled={pending.access === null || busy}
          onclick={grant}
          >{pending.access === 'read_write'
            ? tr('Grant read and write')
            : pending.access === 'read'
              ? tr('Grant read only')
              : tr('Choose the access first')}</button
        >
      </div>
    </div>
  {:else}
    <div class="add">
      <button type="button" class="btn btn-ink" data-testid="pick-folder" bind:this={pickButton} disabled={picking || busy} onclick={pick}
        ><Glyph name="folder" size={16} /> {tr('Choose a folder')}</button
      >
      <form class="typed" onsubmit={useTyped}>
        <label for="typed-path" class="muted sm">{tr('Or type its location')}</label>
        <div class="typed-row">
          <input
            id="typed-path"
            type="text"
            data-testid="typed-path"
            placeholder={exampleFolder()}
            autocomplete="off"
            spellcheck="false"
            bind:value={typed}
          />
          <button type="submit" class="btn btn-outline" data-testid="typed-next">{tr('Next')}</button>
        </div>
      </form>
    </div>
  {/if}

  <h2 class="display d1 sub">{tr('Granted folders')}</h2>
  {#if app.scopes.length === 0}
    <p class="muted" data-testid="no-folders">{tr('None yet. Until you grant a folder, nothing on this computer can be read or changed.')}</p>
  {:else}
    <ul class="list" data-testid="folder-list">
      {#each app.scopes as s (s.path)}
        <li class="row" data-testid="folder-row" bind:this={rows[s.path]}>
          <div class="what">
            <span class="glyph muted"><Glyph name="folder" size={20} /></span>
            <div class="main">
              <PathText value={s.path} copy={tr('Copy the folder path')} copyTestid="folder-copy" />
              <p class="sm meta">
                <span class="strong" data-testid="folder-access">{s.access === 'read' ? tr('Read only') : tr('Read and write')}</span>
                <span class="faint">{tr('granted {time}', { time: when(s.added_at) })}</span>
              </p>
              {#if s.access === 'read_write' && s.exists}
                <label class="sm commands">
                  <input
                    type="checkbox"
                    data-testid="commands-switch"
                    checked={s.commands}
                    disabled={app.busy.has(`commands:${s.path}`) || commandsAsk !== null}
                    onchange={(e) => toggleCommands(s, e)}
                  />
                  <span><span class="strong">{tr('Let the AI run commands in this folder.')}</span> {COMMAND_SENTENCE}</span>
                </label>
              {/if}
              {#if !s.exists}
                <p class="sm missing" data-testid="folder-missing">
                  <Glyph name="failed" size={16} />
                  <span><Tr text="<b>Missing.</b> This folder is not there any more. Nothing in it can be used. If it comes back under the same name, it must be granted again; remove it from the list to tidy up.">{#snippet b(words)}<span class="strong">{words}</span>{/snippet}</Tr></span>
                </p>
              {/if}
            </div>
          </div>
          {#if commandsAsk?.path === s.path && commandsAsk.turn === 'on'}
            <div class="confirm-slot">
              <Confirm
                question={tr('Let the AI run commands in this folder?')}
                confirmLabel={tr('Turn on commands')}
                busy={app.busy.has(`commands:${s.path}`)}
                testid="commands-on-confirm"
                onconfirm={() => void setCommands(s, true, false)}
                oncancel={() => {
                  commandsAsk = null;
                  refocus(() => rows[s.path]?.querySelector<HTMLElement>('[data-testid="commands-switch"]'));
                }}
              >
                {tr('{COMMAND_SENTENCE} A command runs with your rights and can read and change any file you can. Each command asks you first, except in Bypass or where one of your rules allows it.', { COMMAND_SENTENCE })}
              </Confirm>
            </div>
          {:else if commandsAsk?.path === s.path && commandsAsk.turn === 'off'}
            <div class="confirm-slot">
              <Confirm
                question={tr('Turn off commands in this folder?')}
                confirmLabel={tr('Turn off and stop them')}
                otherLabel={tr('Turn off, keep them running')}
                busy={app.busy.has(`commands:${s.path}`)}
                testid="commands-off-confirm"
                onconfirm={() => void setCommands(s, false, true)}
                onother={() => void setCommands(s, false, false)}
                oncancel={() => {
                  commandsAsk = null;
                  refocus(() => rows[s.path]?.querySelector<HTMLElement>('[data-testid="commands-switch"]'));
                }}
              >
                <span data-testid="commands-off-running"
                  >{trn(runningIn(s.path).length, '{n} process the AI started in this folder still runs.', '{n} processes the AI started in this folder still run.')}</span
                >
                {tr('Turning commands off does not stop them by itself.')}
              </Confirm>
            </div>
          {:else if widen === s.path}
            <div class="confirm-slot">
              <Confirm
                question={tr('Allow changes in this folder?')}
                confirmLabel={tr('Change to read and write')}
                busy={busy}
                onconfirm={() => change(s, 'read_write')}
                oncancel={() => {
                  widen = null;
                  refocus(() => rows[s.path]?.querySelector<HTMLElement>('[data-testid="allow-changes"]'));
                }}
              >
                {tr('An AI chat will be able to ask to create, move and delete files here. Each change still asks you first.')}
              </Confirm>
            </div>
          {:else if removing === s.path}
            <div class="confirm-slot">
              <Confirm
                question={tr('Remove this folder from the list?')}
                confirmLabel={tr('Remove')}
                busy={busy}
                testid="remove-confirm"
                onconfirm={() => void remove(s)}
                oncancel={() => {
                  removing = null;
                  refocus(() => rows[s.path]?.querySelector<HTMLElement>('[data-testid="remove-folder"]'));
                }}
              >
                <span data-testid="remove-preview"><SafeText value={say(removal ?? '')} max={2000} /></span>
                {tr('Nothing in the folder is deleted.')}
              </Confirm>
            </div>
          {:else}
            <div class="row-actions">
              {#if s.exists}
                {#if s.access === 'read'}
                  <button type="button" class="text-btn sm" data-testid="allow-changes" disabled={busy} onclick={() => (widen = s.path)}>{tr('Allow changes')}</button>
                {:else}
                  <button type="button" class="text-btn sm" disabled={busy} onclick={() => change(s, 'read')}>{tr('Make read only')}</button>
                {/if}
              {/if}
              <button type="button" class="btn btn-outline" data-testid="remove-folder" disabled={busy} onclick={() => void askRemove(s)}>{tr('Remove')}</button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .explain {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
  }

  .commands {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    margin-top: var(--gm-space-2);
    max-width: 760px;
  }

  .commands input {
    margin-top: 3px;
  }

  .kinds {
    margin: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  .kinds > div {
    display: grid;
    grid-template-columns: 140px minmax(0, 1fr);
    gap: var(--gm-space-4);
  }

  dd {
    margin: 0;
  }

  .add {
    display: grid;
    gap: var(--gm-space-4);
    justify-items: start;
  }

  .typed {
    display: grid;
    gap: var(--gm-space-2);
    width: 100%;
    max-width: 760px;
  }

  .typed-row {
    display: flex;
    gap: var(--gm-space-3);
  }

  .grant {
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-5);
    max-width: 760px;
  }

  .choices {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  .choices legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .choice {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    cursor: pointer;
  }

  .choice:has(input:checked) {
    background: var(--gm-sunk);
    border-color: var(--gm-keyline);
  }

  .actions {
    display: flex;
    gap: var(--gm-space-3);
    flex-wrap: wrap;
  }

  .sub {
    margin-top: var(--gm-space-4);
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .row {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .what {
    display: flex;
    gap: var(--gm-space-4);
    min-width: 0;
  }

  .glyph {
    padding-top: 1px;
  }

  .main {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
    flex: 1;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }

  .missing {
    display: flex;
    gap: var(--gm-space-2);
    align-items: flex-start;
  }

  .missing :global(svg) {
    margin-top: 1px;
  }

  .row-actions {
    display: flex;
    gap: var(--gm-space-4);
    align-items: center;
    padding-left: calc(20px + var(--gm-space-4));
  }

  .confirm-slot {
    padding-left: calc(20px + var(--gm-space-4));
  }
</style>

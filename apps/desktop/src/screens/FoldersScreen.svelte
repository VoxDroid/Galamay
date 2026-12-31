<script lang="ts">
  // The folders the AI works in. Each is one of three: Everything (read,
  // change and run commands), Files only, or Look only. Picking a folder
  // grants it at once as Everything, and its row is the answer. A folder that
  // has a grant already keeps what was chosen for it when it is picked or
  // dropped again: its row is pointed at instead. A dropped folder is asked
  // about first, as dropping is easy to do by accident.
  import type { AppState, Result } from '../lib/state.svelte.ts';
  import type { ProcessInfo, ScopeView } from '../lib/types.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import { refocus } from '../lib/focus.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { folderName } from '../lib/running.ts';
  import { exampleFolder, nativePathsIn, oneLine, visiblePath } from '../lib/text.ts';
  import { onMount, untrack } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  /** What the AI may do in a folder. */
  type Level = 'everything' | 'files' | 'look';
  const levelOf = (s: ScopeView): Level => (s.access === 'read' ? 'look' : s.commands ? 'everything' : 'files');

  /** Puts the level in force into a folder's list, again whenever it changes. */
  const shows = (level: Level) => (list: HTMLSelectElement): void => {
    list.value = level;
  };

  // A granted folder can be moved or deleted at any time; look again while
  // this screen is open.
  onMount(() => {
    app.invalidate('scopes');
    const id = setInterval(() => {
      app.invalidate('scopes');
    }, 4000);
    return () => clearInterval(id);
  });

  /** Whether the field for a typed path is open. */
  let typing = $state(false);
  let typed = $state('');
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  /** The listed folder that was just picked or dropped again. */
  let here = $state<string | null>(null);
  /** The folder that was just added, said aloud: its row shows the rest. */
  let added = $state<string | null>(null);
  /** The folder whose lower level waits for an answer, since programs run in it. */
  let asking = $state<{ path: string; to: 'files' | 'look' } | null>(null);
  /** The folder whose removal is being asked about. */
  let removing = $state<string | null>(null);
  /** What removing it would change, in the engine's words. */
  let removal = $state<string | null>(null);
  let picking = $state(false);
  let pickButton = $state<HTMLButtonElement | null>(null);
  let notNowButton = $state<HTMLButtonElement | null>(null);
  let dropBox = $state<HTMLDivElement | null>(null);
  const rows: Record<string, HTMLLIElement | undefined> = {};

  const busy = $derived(app.busy.has('folders'));

  const trimmed = (p: string): string => p.replaceAll('\\', '/').replace(/\/+$/, '');
  const slashed = (p: string): string => trimmed(p).toLowerCase();

  /** The AI's programs that run now with their folder inside this one. */
  function runningIn(folder: string): ProcessInfo[] {
    const f = slashed(folder);
    return app.runningProcesses.filter((p) => {
      const c = slashed(p.cwd);
      return c === f || c.startsWith(`${f}/`);
    });
  }

  /** Brings a folder's row into view and puts the focus on it. */
  function pointAt(path: string): void {
    refocus(() => {
      const row = rows[path];
      row?.scrollIntoView({ block: 'nearest' });
      return row?.querySelector<HTMLElement>('select, [data-testid="remove-folder"]');
    });
  }

  function already(path: string): void {
    here = path;
    pointAt(path);
  }

  /**
   * Grants a folder as Everything. The app decides whether it has a grant
   * already, by the folder itself and not by its path: that one keeps what was
   * chosen for it, one made again under a listed path is refused, and one that
   * was moved is listed where it is now.
   */
  async function add(path: string): Promise<boolean> {
    error = null;
    note = null;
    here = null;
    added = null;
    const before = new Set(app.scopes.map((s) => s.path));
    const granted: ScopeView[] = [];
    const r = await app.addFolder(path, 'read_write', (s) => granted.push(s));
    if (!r.ok) {
      error = r.error.message;
      return false;
    }
    for (const s of granted) {
      if (before.has(s.path)) already(s.path);
      else {
        added = s.path;
        pointAt(s.path);
      }
    }
    return true;
  }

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
    if (r.path) await add(r.path);
  }

  function openTyping(): void {
    typing = !typing;
    if (typing) refocus(() => document.getElementById('typed-path'));
  }

  async function useTyped(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const t = typed.trim();
    if (t === '') {
      error = tr('Type the location of a folder first, for example {folder}.', { folder: exampleFolder() });
      return;
    }
    if (await add(t)) {
      typed = '';
      typing = false;
    }
  }

  // A dropped folder is asked about. One under a listed path needs no
  // question: adding it cannot grant anything new. The case counts, as two
  // folders may differ in nothing else.
  $effect(() => {
    const dropped = app.droppedFolder;
    if (dropped === null) return;
    untrack(() => {
      if (app.scopes.some((s) => trimmed(s.path) === trimmed(dropped))) void addDropped(dropped);
      else refocus(() => notNowButton);
    });
  });

  function notNow(): void {
    app.droppedFolder = null;
    refocus(() => pickButton);
  }

  async function addDropped(path: string): Promise<void> {
    app.droppedFolder = null;
    await add(path);
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || !(e.target instanceof Node) || !dropBox?.contains(e.target)) return;
    e.preventDefault();
    notNow();
  }

  /** The keys that would change the choice of a closed list at once. */
  const STEPS = /^(?:Arrow(?:Up|Down|Left|Right)|Page(?:Up|Down)|Home|End)$/;

  /** Opens the list for them instead: a level is in force once it is chosen, not passed by. */
  function openInstead(e: KeyboardEvent & { currentTarget: HTMLSelectElement }): void {
    const letter = e.key.length === 1 && e.key !== ' ';
    if (e.altKey || e.ctrlKey || e.metaKey || !(letter || STEPS.test(e.key))) return;
    e.preventDefault();
    try {
      e.currentTarget.showPicker();
    } catch {
      // An engine that cannot open it from here still does with Enter or Space.
    }
  }

  function choose(s: ScopeView, e: Event): void {
    const box = e.currentTarget as HTMLSelectElement;
    const to = box.value as Level;
    // The list shows what is in force until the answer.
    box.value = levelOf(s);
    error = null;
    note = null;
    here = null;
    removing = null;
    if (to !== 'everything' && runningIn(s.path).length > 0) asking = { path: s.path, to };
    else void apply(s, to, false);
  }

  /** One step each, so that no other level is ever in force in between. */
  function setLevel(s: ScopeView, to: Level): Promise<Result> {
    if (to === 'look') return app.setFolderAccess(s.path, 'read');
    if (s.access === 'read') return app.setFolderAccess(s.path, 'read_write', to === 'everything');
    return app.setCommands(s.path, to === 'everything');
  }

  async function apply(s: ScopeView, to: Level, stopThem: boolean): Promise<void> {
    const them = stopThem ? runningIn(s.path) : [];
    const kept = !stopThem && to !== 'everything' && runningIn(s.path).length > 0;
    const r = await setLevel(s, to);
    asking = null;
    pointAt(s.path);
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
    if (kept) note = tr('Programs already running go on; stop them under Running.');
    else if (them.length > 0 && left === 0) note = tr('The programs that ran in this folder were stopped.');
  }

  async function askRemove(s: ScopeView): Promise<void> {
    error = null;
    const r = await app.folderRemoval(s.path);
    if (!r.ok) {
      error = r.error.message;
      return;
    }
    asking = null;
    removal = r.message;
    removing = s.path;
  }

  async function remove(s: ScopeView): Promise<void> {
    let report = '';
    const r = await app.removeFolder(s.path, (m) => (report = m));
    removing = null;
    here = null;
    added = null;
    if (r.ok) {
      error = null;
      note = report;
      refocus(() => pickButton);
    } else {
      error = r.error.message;
    }
  }

  const nameOf = (path: string): string => oneLine(visiblePath(folderName(path)));
</script>

<svelte:window {onkeydown} />

<section aria-labelledby="folders-title" class="screen">
  <h1 id="folders-title" class="display d2">{tr('Folders')}</h1>
  <p class="lg explain">{app.scopes.length === 0 ? tr('Until you add one, the AI can see and change nothing here.') : tr('The AI works in these folders. Commands can reach the whole computer.')}</p>

  <div class="add">
    <button type="button" class="btn btn-ink" data-testid="pick-folder" bind:this={pickButton} disabled={picking || busy} onclick={pick}
      ><Glyph name="folder" size={16} /> {tr('Add a folder')}</button
    >
    <button type="button" class="text-btn sm" data-testid="type-path" aria-expanded={typing} onclick={openTyping}>{tr('Type a path')}</button>
  </div>
  {#if typing}
    <form class="typed" onsubmit={(e) => void useTyped(e)}>
      <input
        id="typed-path"
        type="text"
        data-testid="typed-path"
        aria-label={tr('Location of the folder')}
        placeholder={exampleFolder()}
        autocomplete="off"
        spellcheck="false"
        bind:value={typed}
      />
      <button type="submit" class="btn btn-outline" data-testid="typed-add" disabled={busy}>{tr('Add')}</button>
    </form>
  {/if}

  {#if app.droppedFolder !== null}
    {@const dropped = app.droppedFolder}
    <div class="dropped raised reach" role="group" aria-label={tr('Add this folder?')} data-testid="dropped" bind:this={dropBox}>
      <div id="dropped-path"><PathText value={dropped} raw /></div>
      <div class="actions">
        <button type="button" class="btn btn-ink" data-testid="dropped-add" aria-describedby="dropped-path" disabled={busy} onclick={() => void addDropped(dropped)}>{tr('Add')}</button>
        <button type="button" class="btn btn-outline" data-testid="dropped-not-now" aria-describedby="dropped-path" bind:this={notNowButton} onclick={notNow}>{tr('Not now')}</button>
      </div>
    </div>
  {/if}

  {#if error}<Alert kind="failed" text={nativePathsIn(say(error), [typed, ...app.scopes.map((s) => s.path)])} ondismiss={() => (error = null)} testid="folders-error" />{/if}
  {#if note && !error}<Alert kind="done" text={say(note)} ondismiss={() => (note = null)} testid="folders-note" />{/if}
  <p class="visually-hidden" role="status" data-testid="folder-added">{added === null ? '' : tr('{name} was added.', { name: nameOf(added) })}</p>

  {#if app.scopes.length === 0}
    <p class="muted" data-testid="no-folders">{tr('No folder yet.')}</p>
  {:else}
    <ul class="list" data-testid="folder-list">
      {#each app.scopes as s (s.path)}
        <li class="row" class:here={here === s.path} data-testid="folder-row" bind:this={rows[s.path]}>
          <div class="what">
            <span class="glyph muted"><Glyph name="folder" size={20} /></span>
            <div class="main">
              <span class="strong name" data-testid="folder-name"><SafeText value={folderName(s.path)} max={200} oneLine /></span>
              <span class="sm muted"><PathText value={s.path} copy={tr('Copy the folder path')} copyTestid="folder-copy" /></span>
              {#if here === s.path}<p class="sm strong" role="status" data-testid="folder-here">{tr('Already here.')}</p>{/if}
              {#if !s.exists}
                <p class="sm missing" data-testid="folder-missing">
                  <Glyph name="failed" size={16} />
                  <span><Tr text="<b>Missing.</b> If it moved, add it again where it is now.">{#snippet b(words)}<span class="strong">{words}</span>{/snippet}</Tr></span>
                </p>
              {/if}
            </div>
            <div class="controls">
              {#if s.exists}
                <span class="select">
                  <select
                    data-testid="folder-level"
                    aria-label={tr('What the AI may do in {name}', { name: nameOf(s.path) })}
                    disabled={busy || app.busy.has(`commands:${s.path}`) || asking !== null}
                    onchange={(e) => choose(s, e)}
                    onkeydown={openInstead}
                    {@attach shows(levelOf(s))}
                  >
                    <option value="everything">{tr('Everything: files and commands')}</option>
                    <option value="files">{tr('Files only: no commands')}</option>
                    <option value="look">{tr('Look only: no changes')}</option>
                  </select>
                </span>
              {/if}
              {#if removing !== s.path}
                <button type="button" class="text-btn sm" data-testid="remove-folder" aria-label={tr('Remove {name}', { name: nameOf(s.path) })} disabled={busy} onclick={() => void askRemove(s)}>{tr('Remove')}</button>
              {/if}
            </div>
          </div>
          {#if asking?.path === s.path}
            {@const to = asking.to}
            <div class="confirm-slot">
              <Confirm
                question={to === 'files' ? tr('Change this folder to Files only?') : tr('Change this folder to Look only?')}
                confirmLabel={tr('Change and stop them')}
                otherLabel={tr('Change, keep them running')}
                busy={busy || app.busy.has(`commands:${s.path}`)}
                testid="level-confirm"
                onconfirm={() => void apply(s, to, true)}
                onother={() => void apply(s, to, false)}
                oncancel={() => {
                  asking = null;
                  pointAt(s.path);
                }}
              >
                <span data-testid="level-running">{trn(runningIn(s.path).length, '{n} program the AI started in this folder still runs.', '{n} programs the AI started in this folder still run.')}</span>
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
                <span data-testid="remove-preview"><SafeText value={say(removal ?? '')} max={2000} /></span>{` ${tr('Nothing in the folder is deleted.')}`}
              </Confirm>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <details class="blocked" data-testid="what-stays-blocked">
    <summary class="text-btn sm">{tr('What stays blocked')}</summary>
    <p class="sm muted">
      {tr("The AI's file tools never open these, even inside a folder you added: SSH and cloud keys, files named .env, password and token files such as .npmrc and .git-credentials, browser profiles, and Galamay's own data folder. A command is not held back by this. A whole drive cannot be added.")}
    </p>
  </details>
</section>

<style>
  .screen {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-4);
  }

  .explain {
    max-width: 760px;
  }

  .add,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .typed {
    display: flex;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  .dropped {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-3);
    padding: var(--gm-space-4) var(--gm-space-5);
    max-width: 760px;
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-3);
    padding: var(--gm-space-4) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .row.here {
    background: var(--gm-sunk);
  }

  .what {
    display: grid;
    grid-template-columns: 20px minmax(0, 1fr) auto;
    align-items: start;
    gap: var(--gm-space-3) var(--gm-space-4);
    min-width: 0;
  }

  .glyph {
    padding-top: 2px;
  }

  .main {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
    max-width: 100%;
    min-width: 0;
  }

  /* In a narrow window the choice stands under the folder's name. */
  @media (max-width: 900px) {
    .what {
      grid-template-columns: 20px minmax(0, 1fr);
    }

    .controls {
      grid-column: 2;
    }
  }

  .select,
  .select select {
    max-width: 100%;
    min-width: 0;
  }

  .missing {
    display: flex;
    gap: var(--gm-space-2);
    align-items: flex-start;
  }

  .missing :global(svg) {
    margin-top: 1px;
  }

  .confirm-slot {
    padding-left: calc(20px + var(--gm-space-4));
  }

  .blocked summary {
    list-style: none;
    width: fit-content;
  }

  .blocked summary::-webkit-details-marker {
    display: none;
  }

  .blocked summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .blocked p {
    max-width: 760px;
    padding-top: var(--gm-space-2);
  }
</style>

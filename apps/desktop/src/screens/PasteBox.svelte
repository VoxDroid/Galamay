<script lang="ts">
  // "Add another": one box that takes a command, an address or the config
  // block a README gives. The text may come from anywhere, a chat or a web
  // page, so before anything is saved every command line, argument, address
  // and entry name of it is shown, and the user says yes.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ServerConfig } from '../lib/types.ts';
  import { authOf, blanks, fillIn, makeName, readPaste, secretEntry, withAuth, type Blank, type Pasted, type Read } from '../lib/paste.ts';
  import { isBareProgramName, isFullPath, programNotFullPath, serverAddress, startFolderNotFullPath } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import HostName from '../lib/components/HostName.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { refocus } from '../lib/focus.ts';
  import { SvelteSet } from 'svelte/reactivity';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, servers, onnote }: { app: AppState; servers: ServerConfig[]; onnote: (message: string) => void } = $props();

  /** The most servers the engine takes. */
  const MOST = 16;

  let text = $state('');
  let error = $state<string | null>(null);
  /** The values the block left open, and what was typed for them. */
  let asked = $state<{ read: Extract<Read, { servers: Pasted[] }>; blanks: Blank[] } | null>(null);
  let answers = $state<Record<string, string>>({});
  /** What would be saved, as shown before the yes, and the names whose values are secret. */
  let ready = $state<{ server: ServerConfig; unused: string[]; hidden: string[] }[] | null>(null);
  /** Values of entries and headers are hidden until asked for. */
  let shown = $state(false);
  let box = $state<HTMLTextAreaElement | null>(null);
  let section = $state<HTMLElement | null>(null);
  /** Goes up when what was read no longer stands, so that a look-up still under way is dropped. */
  let round = 0;
  const busy = $derived(app.busy.has('servers') || app.busy.has('find-program'));

  function clear(): void {
    round += 1;
    asked = null;
    ready = null;
    answers = {};
    shown = false;
  }

  function cancel(): void {
    clear();
    error = null;
    refocus(() => box);
  }

  const find = (selector: string): void => refocus(() => section?.querySelector<HTMLElement>(selector));

  // Escape leaves the values form, and a question when the focus is not in it
  // (the question takes its own Escape).
  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || (!asked && !ready) || busy) return;
    if (!(e.target instanceof Element) || !section?.contains(e.target) || e.target.closest('.confirm')) return;
    e.preventDefault();
    cancel();
  }

  /** The server to save, or what is wrong with it. */
  async function config(p: Pasted, name: string): Promise<ServerConfig | string> {
    const base = { name, enabled: true, tools: {}, call_secs: 120, rule: 'ask' as const };
    if (p.how.kind === 'address') {
      const reach = serverAddress(p.how.url);
      if ('error' in reach) return reach.error;
      return { ...base, transport: { kind: reach.kind, url: p.how.url.trim(), headers: withAuth(p.how.headers, authOf(p.how.headers)) } };
    }
    const { command, args, env, cwd } = p.how;
    let program = command;
    if (isBareProgramName(command)) {
      const got = await app.findProgram(command);
      if (!got.ok) return got.error.message;
      if (got.path === null) return tr('No program named {name} was found on this computer. Install it, or put its full path in place of the name.', { name: command });
      program = got.path;
    } else if (!isFullPath(command)) {
      return programNotFullPath();
    }
    if (cwd !== null && cwd !== '' && !isFullPath(cwd)) return startFolderNotFullPath();
    return { ...base, transport: { kind: 'stdio', program, args, ...(cwd ? { cwd } : {}), env } };
  }

  async function prepare(pasted: Pasted[], typed: readonly string[]): Promise<void> {
    if (servers.length + pasted.length > MOST) {
      error = tr('At most {n} tool servers can be added. Remove one first.', { n: MOST });
      return;
    }
    const at = round;
    const taken = new SvelteSet(servers.map((s) => s.name));
    const made: { server: ServerConfig; unused: string[]; hidden: string[] }[] = [];
    for (const p of pasted) {
      const name = makeName(p.name, taken);
      taken.add(name);
      const server = await config(p, name);
      // The box holds something else by now, so this is not asked about.
      if (at !== round) return;
      if (typeof server === 'string') {
        error = server;
        return;
      }
      const hidden = entries(server).filter(([k, v]) => secretEntry(k, v, typed)).map(([k]) => k);
      made.push({ server, unused: p.unused, hidden });
    }
    asked = null;
    ready = made;
  }

  function read(e: SubmitEvent): void {
    e.preventDefault();
    if (busy) return;
    error = null;
    clear();
    const got = readPaste(text);
    if ('error' in got) {
      error = got.error;
      return;
    }
    const open = blanks(got);
    if (open.length > 0) {
      asked = { read: got, blanks: open };
      find('[data-testid="paste-value"]');
    } else void prepare(got.servers, []);
  }

  function filled(e: SubmitEvent): void {
    e.preventDefault();
    if (!asked || busy) return;
    if (asked.blanks.some((b) => !b.optional && !(answers[b.key] ?? '').trim())) {
      error = tr('Fill in every value first.');
      return;
    }
    error = null;
    const typed = asked.blanks.filter((b) => b.secret).map((b) => answers[b.key] ?? '');
    void prepare(fillIn(asked.read.servers, answers), typed.filter((v) => v !== ''));
  }

  async function save(list: { server: ServerConfig }[]): Promise<void> {
    const at = round;
    const added = list.map((x) => x.server);
    const result = await app.saveServers({ servers: [...servers, ...added] });
    if (!result.ok) {
      error = result.error.message;
      find('[data-testid="paste-confirm-yes"]');
      return;
    }
    onnote(tr('Added: {names}.', { names: added.map((s) => s.name).join(', ') }));
    // What was typed into the box meanwhile is kept.
    if (at !== round) return;
    text = '';
    clear();
    refocus(() => box);
  }

  const entries = (s: ServerConfig): [string, string][] => Object.entries(s.transport.kind === 'stdio' ? s.transport.env : s.transport.headers);
</script>

<svelte:window {onkeydown} />

<section class="paste" aria-labelledby="paste-title" bind:this={section}>
  <h2 id="paste-title" class="display d1">{tr('Add another')}</h2>
  <form onsubmit={read} class="entry">
    <label class="field">
      {tr('Paste a command, an address or a config block')}
      <textarea
        rows="4"
        bind:value={text}
        bind:this={box}
        data-testid="paste-text"
        spellcheck="false"
        autocomplete="off"
        oninput={() => {
          // What was shown is not what the box holds any more.
          clear();
          error = null;
        }}></textarea>
    </label>
    <p class="sm muted">{tr('For MCP servers.')}</p>
    {#if !ready && !asked}
      <div><button type="submit" class="btn btn-ink" data-testid="paste-add" disabled={text.trim() === ''} aria-disabled={busy}>{tr('Add')}</button></div>
    {/if}
  </form>

  {#if error}
    <Alert
      kind="failed"
      text={say(error)}
      ondismiss={() => {
        error = null;
        refocus(() => box);
      }}
      testid="paste-error"
    />
  {/if}

  {#if asked}
    <form class="raised values" onsubmit={filled} data-testid="paste-values">
      <p class="lg">{tr('Fill in your own values')}</p>
      {#each asked.blanks as b (b.key)}
        {@const to = b.to}
        <label class="field">
          <SafeText value={b.optional ? tr('{name} (optional)', { name: b.label }) : b.label} max={200} />
          <span class="sm muted" data-testid="paste-value-to">
            {#if to.kind === 'address'}
              <Tr text={'For {server}, which sends it to {host}'}>{#snippet server()}<SafeText value={b.server} max={80} />{/snippet}{#snippet host()}<HostName value={to.host} />{/snippet}</Tr>
            {:else}
              <Tr text={'For {server}, which runs: {command}'}>{#snippet server()}<SafeText value={b.server} max={80} />{/snippet}{#snippet command()}<code class="mono"><SafeText value={to.line} max={100000} /></code>{/snippet}</Tr>
            {/if}
          </span>
          <input type={b.secret ? 'password' : 'text'} autocomplete="off" data-testid="paste-value" bind:value={answers[b.key]} />
        </label>
      {/each}
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="paste-continue" aria-disabled={busy}>{tr('Continue')}</button>
        <button type="button" class="btn btn-outline" data-testid="paste-values-cancel" onclick={cancel}>{tr('Cancel')}</button>
      </div>
    </form>
  {/if}

  {#if ready}
    {@const list = ready}
    <Confirm question={trn(list.length, 'Add this tool server?', 'Add these {n} tool servers?')} confirmLabel={tr('Add and turn on')} {busy} testid="paste-confirm" onconfirm={() => void save(list)} oncancel={cancel}>
      {#each list as { server, unused, hidden } (server.name)}
        {@const t = server.transport}
        <div class="one" data-testid="paste-server">
          <p class="strong mono">{server.name}</p>
          {#if t.kind === 'stdio'}
            <p class="sm">{tr('It runs this program:')}</p>
            <p class="sm"><PathText value={t.program} max={100000} /></p>
            {#if t.args.length > 0}
              <p class="sm">{tr('With these arguments:')}</p>
              <ol class="args sm">
                {#each t.args as a, i (i)}<li><code class="mono"><SafeText value={a} max={100000} /></code></li>{/each}
              </ol>
            {/if}
            {#if t.cwd}<p class="sm">{`${tr('In the folder:')} `}<PathText value={t.cwd} max={100000} /></p>{/if}
          {:else}
            <p class="sm">{tr('It sends what the AI writes in its calls to:')}</p>
            <p class="sm"><code class="mono"><SafeText value={t.url} max={100000} /></code></p>
          {/if}
          {#if entries(server).length > 0}
            <p class="sm">{t.kind === 'stdio' ? tr('Environment:') : tr('Headers:')}</p>
            <ul class="args sm">
              {#each entries(server) as [name, value] (name)}
                <li><code class="mono"><SafeText value={name} max={200} />={#if shown || !hidden.includes(name)}<SafeText value={value} max={100000} />{:else}{'\u{2022}\u{2022}\u{2022}'}{/if}</code></li>
              {/each}
            </ul>
          {/if}
          {#if unused.length > 0}<p class="sm muted">{`${tr('Galamay does not use these fields of the block:')} `}<SafeText value={unused.join(', ')} max={400} /></p>{/if}
        </div>
      {/each}
      {#if list.some((x) => x.hidden.length > 0)}
        <div><button type="button" class="text-btn sm" data-testid="paste-reveal" aria-pressed={shown} onclick={() => (shown = !shown)}>{shown ? tr('Hide the values') : tr('Show the values')}</button></div>
        <p class="sm muted" data-testid="paste-stored">
          {list.some((x) => x.hidden.length > 0 && x.server.transport.kind === 'stdio')
            ? tr("Environment entries are stored unprotected in Galamay's data folder, in mcp-servers.json.")
            : tr("The token is stored unprotected in Galamay's data folder, in mcp-servers.json.")}
        </p>
      {/if}
      {#if list.some((x) => x.server.transport.kind === 'stdio')}
        <p data-testid="paste-rights">{tr('Galamay will start this program with your rights each time it runs.')} {tr('It may download code from the internet.')}</p>
      {/if}
      <p>{`${tr('Its tools are not limited to your folders, and what they do cannot be undone here.')} ${app.status?.mode === 'bypass' ? tr('In Bypass they run without asking.') : ''}`.trim()}</p>
    </Confirm>
  {/if}
</section>

<style>
  .paste,
  .entry,
  .field,
  .one,
  .values {
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .paste {
    max-width: 760px;
  }

  .field {
    gap: var(--gm-space-1);
  }

  .entry textarea {
    resize: vertical;
  }

  .values {
    padding: var(--gm-space-5);
    max-width: 560px;
  }

  /* A long block is read by scrolling, with the answer still below it. */
  .paste :global(.confirm) {
    max-width: 760px;
  }

  .paste :global(.confirm .detail) {
    display: grid;
    gap: var(--gm-space-3);
  }

  .one + .one {
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .args {
    margin: 0;
    padding-left: 1.5em;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }
</style>

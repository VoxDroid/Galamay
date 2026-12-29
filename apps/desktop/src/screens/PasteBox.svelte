<script lang="ts">
  // "Add another": one box that takes a command, an address or the config
  // block a README gives. The text may come from anywhere, a chat or a web
  // page, so before anything is saved every command line, argument, address
  // and entry name of it is shown, and the user says yes.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ServerConfig } from '../lib/types.ts';
  import { blanks, fillIn, makeName, readPaste, type Blank, type Pasted, type Read } from '../lib/paste.ts';
  import { isBareProgramName, isFullPath, programNotFullPath, serverAddress, startFolderNotFullPath } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { refocus } from '../lib/focus.ts';
  import { SvelteSet } from 'svelte/reactivity';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, servers, onnote }: { app: AppState; servers: ServerConfig[]; onnote: (message: string) => void } = $props();

  /** The most servers the engine takes. */
  const MOST = 16;

  let text = $state('');
  let error = $state<string | null>(null);
  /** The values the block left open, and what was typed for them. */
  let asked = $state<{ read: Extract<Read, { servers: Pasted[] }>; blanks: Blank[] } | null>(null);
  let answers = $state<Record<string, string>>({});
  /** What would be saved, as shown before the yes. */
  let ready = $state<{ server: ServerConfig; unused: string[] }[] | null>(null);
  /** Values of entries and headers are hidden until asked for. */
  let shown = $state(false);
  let box = $state<HTMLTextAreaElement | null>(null);
  const busy = $derived(app.busy.has('servers') || app.busy.has('find-program'));

  function clear(): void {
    asked = null;
    ready = null;
    answers = {};
    shown = false;
  }

  function cancel(): void {
    clear();
    refocus(() => box);
  }

  /** The server to save, or what is wrong with it. */
  async function config(p: Pasted, name: string): Promise<ServerConfig | string> {
    const base = { name, enabled: true, tools: {}, call_secs: 120, rule: 'ask' as const };
    if (p.how.kind === 'address') {
      const reach = serverAddress(p.how.url);
      if ('error' in reach) return reach.error;
      return { ...base, transport: { kind: reach.kind, url: p.how.url.trim(), headers: p.how.headers } };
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

  async function prepare(pasted: Pasted[]): Promise<void> {
    if (servers.length + pasted.length > MOST) {
      error = tr('At most {n} tool servers can be added. Remove one first.', { n: MOST });
      return;
    }
    const taken = new SvelteSet(servers.map((s) => s.name));
    const made: { server: ServerConfig; unused: string[] }[] = [];
    for (const p of pasted) {
      const name = makeName(p.name, taken);
      taken.add(name);
      const server = await config(p, name);
      if (typeof server === 'string') {
        error = server;
        return;
      }
      made.push({ server, unused: p.unused });
    }
    asked = null;
    ready = made;
  }

  function read(e: SubmitEvent): void {
    e.preventDefault();
    error = null;
    clear();
    const got = readPaste(text);
    if ('error' in got) {
      error = got.error;
      return;
    }
    const open = blanks(got);
    if (open.length > 0) asked = { read: got, blanks: open };
    else void prepare(got.servers);
  }

  function filled(e: SubmitEvent): void {
    e.preventDefault();
    if (!asked) return;
    if (asked.blanks.some((b) => !b.optional && !(answers[b.key] ?? '').trim())) {
      error = tr('Fill in every value first.');
      return;
    }
    error = null;
    void prepare(fillIn(asked.read.servers, answers));
  }

  async function save(list: { server: ServerConfig }[]): Promise<void> {
    const added = list.map((x) => x.server);
    const result = await app.saveServers({ servers: [...servers, ...added] });
    if (!result.ok) {
      error = result.error.message;
      return;
    }
    text = '';
    clear();
    onnote(tr('Added: {names}.', { names: added.map((s) => s.name).join(', ') }));
    refocus(() => box);
  }

  const secrets = (s: ServerConfig): [string, string][] => Object.entries(s.transport.kind === 'stdio' ? s.transport.env : s.transport.headers);
</script>

<section class="paste" aria-labelledby="paste-title">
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
      <div><button type="submit" class="btn btn-ink" data-testid="paste-add" disabled={busy || text.trim() === ''}>{tr('Add')}</button></div>
    {/if}
  </form>

  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="paste-error" />{/if}

  {#if asked}
    <form class="raised values" onsubmit={filled} data-testid="paste-values">
      <p class="lg">{tr('Fill in your own values')}</p>
      {#each asked.blanks as b (b.key)}
        <label class="field">
          <SafeText value={b.optional ? tr('{name} (optional)', { name: b.label }) : b.label} max={200} />
          <input type={b.secret ? 'password' : 'text'} autocomplete="off" data-testid="paste-value" bind:value={answers[b.key]} />
        </label>
      {/each}
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="paste-continue" disabled={busy}>{tr('Continue')}</button>
        <button type="button" class="btn btn-outline" data-testid="paste-values-cancel" onclick={cancel}>{tr('Cancel')}</button>
      </div>
    </form>
  {/if}

  {#if ready}
    {@const list = ready}
    <Confirm question={trn(list.length, 'Add this tool server?', 'Add these {n} tool servers?')} confirmLabel={tr('Add and turn on')} {busy} testid="paste-confirm" onconfirm={() => void save(list)} oncancel={cancel}>
      {#each list as { server, unused } (server.name)}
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
          {#if secrets(server).length > 0}
            <p class="sm">{t.kind === 'stdio' ? tr('Environment:') : tr('Headers:')}</p>
            <ul class="args sm">
              {#each secrets(server) as [name, value] (name)}
                <li><code class="mono"><SafeText value={name} max={200} />={#if shown}<SafeText value={value} max={100000} />{:else}{'\u{2022}\u{2022}\u{2022}'}{/if}</code></li>
              {/each}
            </ul>
          {/if}
          {#if unused.length > 0}<p class="sm muted">{`${tr('Galamay does not use these fields of the block:')} `}<SafeText value={unused.join(', ')} max={400} /></p>{/if}
        </div>
      {/each}
      {#if list.some((x) => secrets(x.server).length > 0)}
        <div><button type="button" class="text-btn sm" data-testid="paste-reveal" aria-pressed={shown} onclick={() => (shown = !shown)}>{shown ? tr('Hide the values') : tr('Show the values')}</button></div>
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

<script lang="ts">
  // Ready-made tool servers: pick a program, follow its steps, connect. It
  // saves through the same check and the same question as a server typed by
  // hand; the list itself is in lib/ready-servers.ts.
  import type { AppState } from '../lib/state.svelte.ts';
  import { READY_SERVERS, readyConfig, type Launcher, type ReadyServer } from '../lib/ready-servers.ts';
  import { onWindows } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { tick } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let openName = $state<string | null>(null);
  const offered = $derived(READY_SERVERS.filter((r) => onWindows() || !r.windowsOnly));
  const installs = (l: Launcher): Launcher['elsewhere'] => (onWindows() ? { command: l.install } : l.elsewhere);
  const open = $derived(READY_SERVERS.find((r) => r.name === openName) ?? null);
  /** Where the launcher of the open one lies: null while it is looked for, '' when it is not there. */
  let program = $state<string | null>(null);
  let token = $state('');
  /** The launcher's path as it is asked about, or null while nothing is asked. */
  let asking = $state<string | null>(null);
  let error = $state<string | null>(null);
  let panel = $state<HTMLElement | null>(null);

  const servers = $derived(app.mcpConfig?.servers ?? []);
  const busy = $derived(app.busy.has('servers'));
  const has = (name: string): boolean => servers.some((s) => s.name === name);
  const status = $derived(app.servers?.find((s) => s.name === openName));

  async function look(r: ReadyServer): Promise<void> {
    program = null;
    error = null;
    if (r.kind !== 'program') return;
    const got = await app.findProgram(r.program);
    if (openName !== r.name) return;
    program = got.ok ? (got.path ?? '') : '';
    if (!got.ok) error = got.error.message;
  }

  async function show(r: ReadyServer): Promise<void> {
    openName = r.name;
    token = '';
    asking = null;
    void look(r);
    await tick();
    panel?.scrollIntoView({ block: 'nearest' });
    panel?.querySelector<HTMLElement>('h3')?.focus({ preventScroll: true });
  }

  function connect(r: ReadyServer): void {
    if (r.kind === 'address' && r.token?.needed && token.trim() === '') {
      error = tr('Paste the access token first.');
      return;
    }
    error = null;
    asking = program ?? '';
  }

  async function save(r: ReadyServer, found: string): Promise<void> {
    const r2 = await app.saveServers({ servers: [...servers, readyConfig(r, { program: found, token })] });
    asking = null;
    token = '';
    if (!r2.ok) error = r2.error.message;
  }
</script>

<section aria-labelledby="ready-title" class="ready">
  <h2 id="ready-title" class="display d1">{tr('Ready-made connections')}</h2>
  <p class="muted lead">{tr('Pick a program and follow its steps. The AI can then use it, and Galamay asks you before each call.')}</p>

  <ul class="grid" data-testid="ready-list">
    {#each offered as r (r.name)}
      <li>
        <button type="button" class="pick" aria-expanded={openName === r.name} data-testid={`ready-${r.name}`} onclick={() => void (openName === r.name ? (openName = null) : show(r))}>
          <span class="strong">{r.title}</span>
          <span class="sm muted">{r.detail}</span>
          {#if has(r.name)}<span class="sm strong added">{tr('Added')}</span>{/if}
        </button>
      </li>
    {/each}
  </ul>

  {#if open}
    <div class="card panel" bind:this={panel} data-testid="ready-panel">
      <div>
        <h3 class="display d1" tabindex="-1">{tr('Connect {title}', { title: open.title })}</h3>
        <p class="sm muted">{tr('Made by {maker}. Galamay does not control it.', { maker: open.maker })}</p>
      </div>

      <ol class="steps">
        {#if open.kind === 'program' && open.launcher}
          <li data-testid="ready-launcher">
            {#if program === null}
              <p>{tr('Looking for {from}, which starts it.', { from: open.launcher.from })}</p>
            {:else if program === ''}
              {@const install = installs(open.launcher)}
              {#if 'command' in install}
                <p>{onWindows()
                  ? tr('Install {from}, which starts it: open a terminal (press the Windows key, type "terminal", press Enter) and run this.', { from: open.launcher.from })
                  : tr('Install {from}, which starts it: open a terminal and run this.', { from: open.launcher.from })}</p>
                <p class="command"><code class="mono">{install.command}</code> <CopyButton text={install.command} what={tr('Copy the command')} /></p>
              {:else}
                <p>{tr('Install {from}, which starts it. {text}', { from: open.launcher.from, text: install.text })}</p>
              {/if}
              <p>{tr('Then quit Galamay from its icon near the clock and start it again, so that it sees {from}.', { from: open.launcher.from })}</p>
              <button type="button" class="btn btn-outline" data-testid="ready-look-again" disabled={app.busy.has('find-program')} onclick={() => void look(open)}>{tr('Look again')}</button>
            {:else}
              <p>{tr('{from} is installed. Nothing to do here.', { from: open.launcher.from })}</p>
            {/if}
          </li>
        {/if}
        {#each open.steps as s (s.text)}
          <li>
            <p>{s.text}</p>
            {#if s.command}<p class="command"><code class="mono">{s.command}</code> <CopyButton text={s.command} what={tr('Copy the command')} /></p>{/if}
          </li>
        {/each}
        {#if !has(open.name) && open.kind === 'address' && open.token}
          <li>
            <label class="token">{`${open.token.label} `}<input type="password" bind:value={token} autocomplete="off" data-testid="ready-token" /></label>
            <p class="sm muted">{tr("It is stored unprotected in Galamay's data folder, in mcp-servers.json.")}</p>
          </li>
        {/if}
        <li>
          {#if has(open.name)}
            <div role="status" data-testid="ready-state" data-state={status?.state ?? 'unknown'}>
              {#if status?.state === 'ready'}
                <p class="strong">{tr('Connected. Now ask for it in your chat, for example:')}</p>
                <p class="command"><q>{open.ask}</q> <CopyButton text={open.ask} what={tr('Copy the example')} /></p>
              {:else if status?.state === 'failed'}
                <p class="strong">{tr('It did not connect.')}</p>
                {#if status.error}<p class="sm"><SafeText value={say(status.error)} max={400} /></p>{/if}
                <p>{tr('Check the steps above, then try again.')}</p>
                <button type="button" class="btn btn-ink" data-testid="ready-retry" disabled={app.busy.has(`server:${open.name}`)} onclick={() => void app.reconnectServer(open.name)}>{tr('Try again')}</button>
              {:else if status?.state === 'off' || status?.state === 'blocked'}
                <p>{tr('It is added, but turned off. Turn it on in the list above.')}</p>
              {:else}
                <p class="strong">{tr('Connecting.')}</p>
                <p>{tr('The first time can take a few minutes, because its program is downloaded.')}</p>
              {/if}
            </div>
          {:else if asking !== null}
            {@const found = asking}
            <Confirm question={tr('Connect {title}?', { title: open.title })} confirmLabel={tr('Connect')} {busy} testid="ready-confirm" onconfirm={() => void save(open, found)} oncancel={() => (asking = null)}>
              {#if open.kind === 'program'}
                <p>
                  {tr('Galamay will start this program with your rights each time it runs.')}
                  {open.launcher ? tr('It downloads the server from the internet, and newer versions of it later.') : ''}
                </p>
                <p class="sm"><PathText value={found} /> <code class="mono">{open.args.join(' ')}</code></p>
              {:else}
                <p>{token.trim() ? tr('What the AI writes in its calls is sent to this address, with your token:') : tr('What the AI writes in its calls is sent to this address:')}</p>
                <p class="sm"><code class="mono">{open.url}</code></p>
              {/if}
              <p>{`${tr('Its tools are not limited to your folders, and what they do cannot be undone here.')} ${open.note ?? ''}`}</p>
            </Confirm>
          {:else}
            <button type="button" class="btn btn-ink" data-testid="ready-connect" disabled={busy || (open.kind === 'program' && !program)} onclick={() => connect(open)}>{tr('Connect {title}', { title: open.title })}</button>
            {#if open.note}<p class="sm muted">{open.note}</p>{/if}
          {/if}
        </li>
      </ol>
      {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="ready-error" />{/if}
    </div>
  {/if}
</section>

<style>
  .ready,
  .panel {
    display: grid;
    gap: var(--gm-space-4);
  }

  .lead {
    max-width: 760px;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .pick {
    display: flex;
    flex-direction: column;
    gap: var(--gm-space-1);
    width: 100%;
    height: 100%;
    padding: var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-root) var(--gm-radius-md) var(--gm-radius-md) var(--gm-radius-md);
    background: var(--gm-surface);
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .pick:hover,
  .pick[aria-expanded='true'] {
    border-color: var(--gm-keyline);
  }

  .pick[aria-expanded='true'] {
    background: var(--gm-sunk);
  }

  .pick:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: 2px;
  }

  .added {
    margin-top: auto;
    color: var(--gm-status-done-fg);
  }

  .panel h3:focus {
    outline: none;
  }

  .steps {
    display: grid;
    gap: var(--gm-space-5);
    max-width: 760px;
    margin: 0;
    padding-left: 1.5em;
  }

  .steps li::marker {
    font-weight: var(--gm-weight-strong);
  }

  .steps li > :global(* + *),
  .steps li > div > :global(* + *) {
    margin-top: var(--gm-space-3);
  }

  .steps :global(.detail) {
    display: grid;
    gap: var(--gm-space-3);
    overflow-wrap: anywhere;
  }

  .command {
    overflow-wrap: anywhere;
  }

  .command code {
    padding: var(--gm-space-1) var(--gm-space-2);
    border-radius: var(--gm-radius-sm);
    background: var(--gm-sunk);
  }

  .token {
    display: grid;
    gap: var(--gm-space-1);
  }
</style>

<script lang="ts">
  // "Edit by hand": every field of a saved tool server. The whole set is
  // saved, which the engine checks first; a program that would be started
  // differently is asked about before.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ServerConfig } from '../lib/types.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { refocus } from '../lib/focus.ts';
  import { authOf, withAuth } from '../lib/paste.ts';
  import { isBareProgramName, isFullPath, programNotFullPath, serverAddress, startFolderNotFullPath } from '../lib/text.ts';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let {
    app,
    server,
    servers,
    ondone,
    oncancel,
  }: {
    app: AppState;
    server: ServerConfig;
    /** Every saved server. */
    servers: ServerConfig[];
    /** Saved: the name it has now, and what to say. */
    ondone: (name: string, message: string) => void;
    oncancel: () => void;
  } = $props();

  const busy = $derived(app.busy.has('servers'));

  /** The fields, filled from the server as it was when the form opened. */
  function fields(s: ServerConfig) {
    const t = s.transport;
    const auth = t.kind !== 'stdio' ? (authOf(t.headers) ?? '') : '';
    const bearer = auth.startsWith('Bearer ');
    return {
      was: s.name,
      name: s.name,
      kind: t.kind === 'stdio' ? 'stdio' : 'http',
      program: t.kind === 'stdio' ? t.program : '',
      args: t.kind === 'stdio' ? t.args.join('\n') : '',
      cwd: t.kind === 'stdio' ? (t.cwd ?? '') : '',
      env: t.kind === 'stdio' ? Object.entries(t.env).map(([k, v]) => `${k}=${v}`).join('\n') : '',
      url: t.kind !== 'stdio' ? t.url : '',
      token: bearer ? auth.slice(7) : '',
      /** A sign-in header that is no Bearer token: kept, unless replaced or removed. */
      other: auth !== '' && !bearer ? auth : null,
      dropOther: false,
      callSecs: String(s.call_secs),
    };
  }
  // svelte-ignore state_referenced_locally
  let form = $state(fields(server));
  let error = $state<string | null>(null);
  let askStart = $state<{ server: ServerConfig; program: string } | null>(null);
  let first = $state<HTMLInputElement | null>(null);
  $effect(() => {
    first?.focus();
  });
  let box = $state<HTMLFormElement | null>(null);

  const focusOn = (testid: string): void => refocus(() => box?.querySelector<HTMLElement>(`[data-testid="${testid}"]`));

  function closeQuestion(): void {
    askStart = null;
    focusOn('server-save');
  }

  // Escape is Cancel. The question takes its own while the focus is in it;
  // from the fields, it closes the question first.
  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || busy) return;
    if (!(e.target instanceof Element) || !box?.contains(e.target) || e.target.closest('.confirm')) return;
    e.preventDefault();
    if (askStart) closeQuestion();
    else oncancel();
  }

  // ---- finding a program typed by name alone --------------------------
  /** What the last look-up gave, and for which name. Shown only while the field still holds that name. */
  let looked = $state<{ name: string; path: string | null; failed: string | null } | null>(null);
  const bareName = $derived(form.kind === 'stdio' && isBareProgramName(form.program) ? form.program.trim() : null);
  const finding = $derived(app.busy.has('find-program'));
  const lookedNow = $derived(looked !== null && looked.name === bareName ? looked : null);

  async function findIt(name: string): Promise<void> {
    if (finding) return;
    const r = await app.findProgram(name);
    looked = r.ok ? { name, path: r.path, failed: null } : { name, path: null, failed: r.error.message };
    // The button makes way for the answer to it, when something was found.
    focusOn(r.ok && r.path !== null ? 'server-found-use' : 'server-find-it');
  }

  function leave(): void {
    looked = null;
    focusOn('server-find-it');
  }

  /** Puts the found path in the field. Nothing is saved until Save. */
  function useFound(path: string): void {
    form.program = path;
    error = null;
    looked = null;
    focusOn('server-program');
  }

  function lines(s: string): string[] {
    return s.split(/\r?\n/u).filter((l) => l.trim() !== '');
  }

  /** The server the form describes, or a sentence saying what is wrong. */
  function fromForm(): ServerConfig | string {
    const f = form;
    const name = f.name.trim();
    if (!/^[a-z][a-z0-9_-]{0,23}$/u.test(name)) {
      return tr('A name is 1 to 24 small letters, digits, - or _, starting with a letter, such as github.');
    }
    if (servers.some((s) => s.name === name && s.name !== f.was)) return tr('Another server has that name.');
    const secs = Number(f.callSecs);
    if (!Number.isInteger(secs) || secs < 1 || secs > 3600) return tr('The time limit per call is a whole number of seconds from 1 to 3,600.');
    const base = { name, enabled: server.enabled, tools: server.tools, call_secs: secs, rule: server.rule };
    if (f.kind === 'stdio') {
      if (f.program.trim() === '') return tr('Type the full path of the program.');
      if (!isFullPath(f.program.trim())) return programNotFullPath();
      if (f.cwd.trim() !== '' && !isFullPath(f.cwd.trim())) return startFolderNotFullPath();
      const env: Record<string, string> = {};
      for (const l of lines(f.env)) {
        const at = l.indexOf('=');
        if (at <= 0) return tr('Each environment entry is NAME=value; this one is not: {entry}', { entry: l });
        env[l.slice(0, at).trim()] = l.slice(at + 1);
      }
      const cwd = f.cwd.trim();
      return { ...base, transport: { kind: 'stdio', program: f.program.trim(), args: lines(f.args), ...(cwd ? { cwd } : {}), env } };
    }
    if (f.url.trim() === '') return tr('Type the address of the server, starting with https:// or wss://.');
    const reach = serverAddress(f.url);
    if ('error' in reach) return reach.error;
    const typed = f.token.trim();
    const kept = f.dropOther ? undefined : (f.other ?? undefined);
    const headers = withAuth(server.transport.kind === 'stdio' ? {} : server.transport.headers, typed ? `Bearer ${typed}` : kept);
    return { ...base, transport: { kind: reach.kind, url: f.url.trim(), headers } };
  }

  function submit(e: SubmitEvent): void {
    e.preventDefault();
    if (busy) return;
    const s = fromForm();
    if (typeof s === 'string') {
      error = s;
      return;
    }
    error = null;
    if (s.transport.kind === 'stdio' && JSON.stringify(server.transport) !== JSON.stringify(s.transport)) askStart = { server: s, program: s.transport.program };
    else void save(s);
  }

  async function save(s: ServerConfig): Promise<void> {
    const was = form.was;
    const r = await app.saveServers({ servers: servers.map((x) => (x.name === was ? s : x)) });
    askStart = null;
    if (r.ok) ondone(s.name, tr('Server {name} changed.', { name: s.name }));
    else {
      error = r.error.message;
      focusOn('server-save');
    }
  }
</script>

<svelte:window {onkeydown} />

<form bind:this={box} class="form" novalidate onsubmit={submit} data-testid="server-form" aria-label={tr('Change {name}', { name: server.name })}>
  <label>{tr('Name')} <input type="text" bind:value={form.name} bind:this={first} data-testid="server-name" autocomplete="off" /></label>
  <fieldset class="kind">
    <legend class="strong sm">{tr('What it is')}</legend>
    <label><input type="radio" name={`kind-${server.name}`} value="stdio" bind:group={form.kind} data-testid="server-kind-stdio" /> {tr('A program on this computer')}</label>
    <label><input type="radio" name={`kind-${server.name}`} value="http" bind:group={form.kind} data-testid="server-kind-http" /> {tr('An address')}</label>
  </fieldset>
  {#if form.kind === 'stdio'}
    <label>{tr('Program (its full path)')} <input type="text" bind:value={form.program} data-testid="server-program" autocomplete="off" /></label>
    {#if bareName !== null}
      {@const bare = bareName}
      <div class="find" data-testid="server-find">
        {#if lookedNow?.path != null}
          {@const found = lookedNow.path}
          <p class="sm" data-testid="server-found">
            <Tr text={'{name} was found here: {path}'}>
              {#snippet name()}<SafeText value={bare} max={80} />{/snippet}
              {#snippet path()}<PathText value={found} />{/snippet}
            </Tr>
          </p>
          <p class="sm muted">{tr('Check that this is the program you mean. Nothing is saved until you choose Save.')}</p>
          <div class="actions">
            <button type="button" class="btn btn-outline" data-testid="server-found-use" onclick={() => useFound(found)}>{tr('Use this path')}</button>
            <button type="button" class="btn btn-outline" data-testid="server-found-leave" onclick={leave}>{tr('Leave it as typed')}</button>
          </div>
        {:else}
          {#if lookedNow?.failed != null}
            <p class="sm" data-testid="server-find-failed"><SafeText value={say(lookedNow.failed)} max={400} /></p>
          {:else if lookedNow}
            <p class="sm" data-testid="server-not-found">
              <Tr text={'No program named {name} was found in the folders of PATH. Type its full path.'}>{#snippet name()}<SafeText value={bare} max={80} />{/snippet}</Tr>
            </p>
          {:else}
            <p class="sm muted">{tr('A name alone is not looked up when the server starts. Galamay can look for its full path now.')}</p>
          {/if}
          <div class="actions">
            <button type="button" class="btn btn-outline" data-testid="server-find-it" aria-disabled={finding} onclick={() => void findIt(bare)}>{tr('Find it')}</button>
          </div>
        {/if}
      </div>
    {/if}
    <label>{tr('Arguments, one per line')} <textarea rows="3" bind:value={form.args} data-testid="server-args"></textarea></label>
    <label>{tr('Folder it starts in (optional)')} <input type="text" bind:value={form.cwd} data-testid="server-cwd" autocomplete="off" /></label>
    <label>{tr('Environment entries, NAME=value, one per line')} <textarea rows="3" bind:value={form.env} data-testid="server-env"></textarea></label>
    <p class="sm muted">{tr("Environment entries are stored unprotected in Galamay's data folder, in mcp-servers.json.")}</p>
  {:else}
    <label>{tr('Address')} <input type="url" bind:value={form.url} data-testid="server-url" autocomplete="off" placeholder={tr('https:// or wss://')} /></label>
    <p class="sm muted" data-testid="server-url-note">{tr('A wss:// or ws:// address is reached over a WebSocket; the older HTTP with server-sent events is found by itself. http:// and ws:// work for this computer only.')}</p>
    <label>{tr('Token (optional)')} <input type="password" bind:value={form.token} data-testid="server-token" autocomplete="off" /></label>
    {#if form.other !== null}
      <p class="sm" data-testid="server-other-auth">{tr('An Authorization header that is not a Bearer token is saved. It is kept unless you type a token here or remove it.')}</p>
      <label class="drop"><input type="checkbox" bind:checked={form.dropOther} data-testid="server-drop-auth" /> {tr('Remove that header')}</label>
    {/if}
    <p class="sm muted" data-testid="server-token-note">{tr("The token is stored unprotected in Galamay's data folder, in mcp-servers.json.")}</p>
  {/if}
  <label>{tr('Time limit per call, in seconds')} <input type="number" min="1" max="3600" bind:value={form.callSecs} data-testid="server-call-secs" /></label>
  {#if error}
    <Alert
      kind="failed"
      text={say(error)}
      ondismiss={() => {
        error = null;
        refocus(() => first);
      }}
      testid="server-form-error"
    />
  {/if}
  {#if askStart}
    <Confirm
      question={tr('Start {name} as a tool server?', { name: askStart.server.name })}
      confirmLabel={tr('Save and start it')}
      {busy}
      testid="server-start-confirm"
      onconfirm={() => askStart && void save(askStart.server)}
      oncancel={closeQuestion}
    >
      <span data-testid="server-start-sentence">{tr('Galamay will start this program with your rights each time it runs.')}</span>
      <PathText value={askStart.program} />
    </Confirm>
  {:else}
    <div class="actions">
      <button type="submit" class="btn btn-ink" data-testid="server-save" aria-disabled={busy}>{tr('Save')}</button>
      <button type="button" class="btn btn-outline" data-testid="server-cancel" onclick={oncancel}>{tr('Cancel')}</button>
    </div>
  {/if}
</form>

<style>
  .form,
  .find {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .form label {
    display: grid;
    gap: var(--gm-space-1);
  }

  .kind {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .form .kind label,
  .form label.drop {
    display: flex;
    gap: var(--gm-space-2);
    align-items: center;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }
</style>

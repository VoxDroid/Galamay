<script lang="ts">
  // One connection on the Tools page, added or not: its name, what it is for,
  // one switch, one line of how it is doing with the button that fixes it,
  // and everything else behind Details. A server's own words (its name for
  // itself, its tools' descriptions, its errors) are shown as its words, in
  // plain text.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ServerConfig, ServerRule, ServerStatus, ServerTool } from '../lib/types.ts';
  import { readyConfig, type About, type Launcher, type ReadyServer } from '../lib/ready-servers.ts';
  import { authOf, makeName, withAuth } from '../lib/paste.ts';
  import { refocus } from '../lib/focus.ts';
  import { onWindows } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import HostName from '../lib/components/HostName.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import ServerForm from './ServerForm.svelte';
  import SignInBlock from './SignInBlock.svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let {
    app,
    title,
    about,
    ready,
    server,
    servers,
    status,
    found = false,
    onnote,
  }: {
    app: AppState;
    title: string;
    about: About;
    /** The ready-made connection this card is, when it is one. */
    ready: ReadyServer | null;
    /** The saved server, when it is added. */
    server: ServerConfig | null;
    /** Every saved server. */
    servers: ServerConfig[];
    status?: ServerStatus | undefined;
    /** Its program is on this computer. */
    found?: boolean;
    /** Says what was done, above the cards. */
    onnote: (message: string) => void;
  } = $props();

  const uid = $props.id();
  const busy = $derived(app.busy.has('servers'));
  /** The approval mode asks before changes, so what a server's calls do is a question. */
  const asks = $derived(app.status?.mode !== 'bypass');
  const on = $derived(server !== null && server.enabled && server.rule !== 'block');
  const transport = $derived(server?.transport ?? null);
  const hasToken = $derived(transport !== null && transport.kind !== 'stdio' && Boolean(authOf(transport.headers)));
  /** The name it is saved under, when the card calls it something else. */
  const savedAs = $derived(ready && server && server.name !== ready.name ? server.name : null);

  let error = $state<string | null>(null);
  /** What is asked before a ready-made connection is added. */
  let step = $state<{ at: 'token' } | { at: 'install'; launcher: Launcher } | { at: 'confirm'; program: string } | null>(null);
  let token = $state('');
  let removing = $state(false);
  let editing = $state(false);
  let ruling = $state(false);
  let allowing = $state<string | null>(null);
  let toggle = $state<HTMLInputElement | null>(null);
  let details = $state<HTMLDetailsElement | null>(null);
  let card = $state<HTMLLIElement | null>(null);

  /** Puts the focus on that part of the card, once it is drawn. */
  const focusOn = (testid: string): void => refocus(() => card?.querySelector<HTMLElement>(`[data-testid="${testid}"]`));

  const phase = $derived(server === null ? 'none' : (status?.state ?? 'unknown'));
  const signingIn = $derived(status !== undefined && (status.sign_in.state === 'waiting' || status.sign_in.state === 'failed'));
  const needsSignIn = $derived(on && (phase === 'sign_in' || signingIn));
  /** A token box in place of a sign-in: the server took one and turned it away, or is one that only takes a token. */
  const asksToken = $derived(on && phase === 'sign_in' && !signingIn && (hasToken || (ready?.kind === 'address' && ready.token?.needed === true)));
  /** The address that token goes with. */
  const tokenFor = $derived(asksToken && server && server.transport.kind !== 'stdio' ? { name: server.name, to: server.transport } : null);

  function line(): string {
    if (server === null) {
      if (found) return tr('On this computer');
      return ready?.kind === 'address' && ready.url.startsWith('https:') ? tr('An online service') : '';
    }
    if (server.rule === 'block') return tr('Blocked: it is never started.');
    if (!server.enabled) return tr('Off');
    const program = server.transport.kind === 'stdio';
    const there = ready?.there ?? '';
    const still = ready?.still ?? '';
    switch (status?.state) {
      case undefined:
        return tr('Not known yet');
      case 'connecting':
        return program ? tr('Connecting. The first time can take a few minutes, while it downloads.') : tr('Connecting.');
      case 'ready':
        return `${trn(status.tools.length, 'Connected, {n} tool.', 'Connected, {n} tools.')} ${still}`.trim();
      case 'failed':
        return `${program ? tr('Not connected.') : tr('Not connected. Galamay keeps trying.')} ${there}`.trim();
      case 'sign_in':
        return hasToken ? tr('It did not accept the token.') : ready?.kind === 'address' && ready.token?.needed ? tr('It needs an access token.') : tr('It asks you to sign in.');
      case 'blocked':
        return tr('Blocked: it is never started.');
      case 'off':
        return tr('Off');
    }
  }

  // ---- adding a ready-made one ----------------------------------------
  function freshName(r: ReadyServer): string {
    return makeName(r.name, new Set(servers.map((s) => s.name)));
  }

  async function add(r: ReadyServer, program: string): Promise<void> {
    const made = { ...readyConfig(r, { program, token }), name: freshName(r) };
    const result = await app.saveServers({ servers: [...servers, made] });
    if (!result.ok) {
      // What was typed stays, so it need not be fetched again.
      error = result.error.message;
      focusOn(step === null ? 'server-switch' : step.at === 'token' ? 'ready-token' : 'ready-confirm-yes');
      return;
    }
    error = null;
    token = '';
    step = null;
    onnote(tr('{name} is on.', { name: r.title }));
    refocus(() => toggle);
  }

  /** Looks for what starts a program, then asks or says how to get it. */
  async function look(r: Extract<ReadyServer, { kind: 'program' }>): Promise<void> {
    const got = await app.findProgram(r.program);
    if (!got.ok) {
      error = got.error.message;
    } else if (got.path !== null) {
      step = { at: 'confirm', program: got.path };
    } else if (r.launcher) {
      step = { at: 'install', launcher: r.launcher };
    } else {
      error = tr('No program named {name} was found on this computer.', { name: r.program });
    }
  }

  function start(r: ReadyServer): void {
    error = null;
    if (r.kind === 'program') void look(r);
    else if (r.token) {
      step = { at: 'token' };
      focusOn('ready-token');
    } else void add(r, '');
  }

  function withToken(e: SubmitEvent, r: ReadyServer): void {
    e.preventDefault();
    if (busy) return;
    if (r.kind === 'address' && r.token?.needed && token.trim() === '') {
      error = tr('Paste the access token first.');
      return;
    }
    error = null;
    void add(r, '');
  }

  function cancel(): void {
    step = null;
    token = '';
    error = null;
    refocus(() => toggle);
  }

  function lookAgain(r: ReadyServer): void {
    if (r.kind === 'program' && !app.busy.has('find-program')) void look(r);
  }

  // Escape leaves what is open here. A question takes its own Escape while
  // the focus is in it.
  function onkeydown(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || e.defaultPrevented || busy) return;
    const at = e.target;
    if (!(at instanceof Element) || !card?.contains(at) || at.closest('.confirm')) return;
    if (step) cancel();
    else if (at.closest('[data-testid="server-new-token"]')) {
      token = '';
      error = null;
      refocus(() => toggle);
    } else return;
    e.preventDefault();
  }

  const install = (l: Launcher): Launcher['elsewhere'] => (onWindows() ? { command: l.install } : l.elsewhere);

  // ---- changes to a saved one ------------------------------------------
  async function change(name: string, f: (s: ServerConfig) => ServerConfig, done: string): Promise<boolean> {
    const result = await app.saveServers({ servers: servers.map((s) => (s.name === name ? f(s) : s)) });
    if (result.ok) {
      error = null;
      onnote(done);
    } else {
      error = result.error.message;
    }
    return result.ok;
  }

  function flip(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    // The switch shows what is saved, until that changes.
    box.checked = on;
    if (busy || app.busy.has('find-program')) return;
    if (server === null) {
      if (ready && step === null) start(ready);
      return;
    }
    const name = server.name;
    if (on) void change(name, (s) => ({ ...s, enabled: false }), tr('{name} is off.', { name }));
    else void change(name, (s) => ({ ...s, enabled: true, rule: s.rule === 'block' ? 'ask' : s.rule }), tr('{name} is on.', { name }));
  }

  /** A new token in place of the one turned away. */
  async function saveToken(e: SubmitEvent, name: string, to: Extract<ServerConfig['transport'], { url: string }>): Promise<void> {
    e.preventDefault();
    if (busy) return;
    const typed = token.trim();
    if (typed === '') {
      error = tr('Paste the access token first.');
      return;
    }
    const transport = { ...to, headers: withAuth(to.headers, `Bearer ${typed}`) };
    const same = JSON.stringify(transport) === JSON.stringify(to);
    if (!(await change(name, (s) => ({ ...s, transport }), tr('The token of {name} is saved.', { name })))) {
      focusOn('ready-token');
      return;
    }
    token = '';
    refocus(() => toggle);
    // The same token again changes nothing saved, so it is tried here.
    if (same) await app.reconnectServer(name);
  }

  const RULES: readonly { value: ServerRule; label: string; detail: string }[] = [
    { value: 'ask', label: tr('Ask'), detail: tr('Its calls ask you, except those of a tool you allow below.') },
    {
      value: 'allow',
      label: tr('Allow'),
      detail: tr('Its tools run without asking in Auto mode. In Manual and Accept edits they still ask. A tool you switched off stays off.'),
    },
    { value: 'block', label: tr('Block'), detail: tr('Galamay does not start it, the AI is not told about its tools, and any call is refused.') },
  ];

  async function allowServer(name: string): Promise<void> {
    ruling = false;
    await change(name, (x) => ({ ...x, rule: 'allow' }), tr('{name} now runs without asking in Auto mode.', { name }));
    focusOn('server-rule-allow');
  }

  function setRule(name: string, rule: ServerRule): void {
    if (rule === 'allow') {
      ruling = true;
      return;
    }
    ruling = false;
    void change(
      name,
      (s) => ({ ...s, rule }),
      rule === 'block' ? tr('{name} is blocked. Its tools are no longer offered to the AI.', { name }) : tr('{name} is no longer blocked or allowed.', { name }),
    );
  }

  function pickRule(e: Event, saved: ServerConfig, rule: ServerRule): void {
    // The buttons show the rule in force until it is saved.
    (e.currentTarget as HTMLElement).closest('fieldset')?.querySelectorAll('input').forEach((b) => (b.checked = b.value === saved.rule));
    if (!busy) setRule(saved.name, rule);
  }

  function blockBox(e: Event, saved: ServerConfig): void {
    const box = e.currentTarget as HTMLInputElement;
    const blocked = saved.rule === 'block';
    box.checked = blocked;
    if (!busy) setRule(saved.name, blocked ? 'ask' : 'block');
  }

  async function setTool(name: string, tool: string, set: Partial<{ enabled: boolean; allow: boolean }>, done: string): Promise<void> {
    await change(name, (s) => {
      const was = s.tools[tool] ?? { enabled: true, allow: false };
      return { ...s, tools: { ...s.tools, [tool]: { ...was, ...set } } };
    }, done);
  }

  function flipTool(name: string, t: ServerTool, e: Event): void {
    if (busy) {
      (e.currentTarget as HTMLInputElement).checked = t.enabled;
      return;
    }
    void setTool(name, t.name, { enabled: !t.enabled }, t.enabled ? tr('{name} is off.', { name: t.call_name }) : tr('{name} is on.', { name: t.call_name }));
  }

  function toggleAllow(name: string, t: ServerTool, e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    box.checked = t.allow;
    if (busy) return;
    if (t.allow) void setTool(name, t.name, { allow: false }, tr('{name} asks before each call again.', { name: t.call_name }));
    else allowing = t.name;
  }

  /** The box that asked, once it is drawn again: the tool's by its place in the list. */
  const allowBox = (at: number): void => refocus(() => card?.querySelectorAll<HTMLElement>('[data-testid="server-tool"]')[at]?.querySelector<HTMLElement>('[data-testid="tool-allow"]'));

  async function allowTool(name: string, t: ServerTool, at: number): Promise<void> {
    allowing = null;
    await setTool(name, t.name, { allow: true }, tr('{name} now runs without asking.', { name: t.call_name }));
    allowBox(at);
  }

  async function remove(name: string): Promise<void> {
    // A ready-made card stays and takes the focus back; another goes with its server.
    const stays = ready !== null;
    const result = await app.saveServers({ servers: servers.filter((s) => s.name !== name) });
    removing = false;
    if (result.ok) {
      error = null;
      onnote(tr('Server {name} removed. Its tools are no longer offered to the AI.', { name }));
      if (stays) refocus(() => toggle);
      else refocus(() => document.getElementById('tools-title'));
    } else {
      error = result.error.message;
      focusOn('server-remove');
    }
  }

  function keep(): void {
    removing = false;
    focusOn('server-remove');
  }

  function edit(): void {
    if (!busy) editing = true;
  }

  function askRemove(): void {
    if (!busy) removing = true;
  }

  function edited(name: string, message: string): void {
    editing = false;
    onnote(message);
    // Under a new name it is another card: the page's title keeps the focus.
    if (name === server?.name) refocus(() => details?.querySelector('summary'));
    else refocus(() => document.getElementById('tools-title'));
  }

  const fail = (message: string | null): void => {
    error = message;
  };

</script>

<svelte:window {onkeydown} />

<li bind:this={card} class="card tool reach" data-testid={server ? 'server-row' : 'ready-row'} data-name={server?.name ?? ready?.name} data-ready={ready?.name} data-state={phase}>
  <div class="head">
    <h2 class="strong name"><SafeText value={title} oneLine /></h2>
    <input
      type="checkbox"
      role="switch"
      class="switch"
      aria-label={savedAs === null ? title : `${title} (${savedAs})`}
      aria-describedby={`${uid}-state`}
      data-testid="server-switch"
      bind:this={toggle}
      checked={on}
      disabled={app.mcpConfig === null}
      aria-disabled={busy || app.busy.has('find-program')}
      onchange={flip}
    />
  </div>

  <p class="sm muted">
    {#if about.kind === 'said'}
      {about.text}
    {:else if about.kind === 'program'}
      {@const file = about.name}
      <Tr text={'A program on this computer: {name}'}>{#snippet name()}<SafeText value={file} max={60} oneLine />{/snippet}</Tr>
    {:else}
      {@const at = about.host}
      <Tr text={'At {host}'}>{#snippet host()}<HostName value={at} />{/snippet}</Tr>
    {/if}
  </p>
  {#if savedAs !== null}
    {@const saved = savedAs}
    <p class="sm muted" data-testid="server-saved-as"><Tr text={'Saved as {name}'}>{#snippet name()}<SafeText value={saved} max={60} oneLine />{/snippet}</Tr></p>
  {/if}

  <p class="sm state" id={`${uid}-state`} data-testid="server-state" role="status">{line()}</p>

  {#if error}
    <Alert
      kind="failed"
      text={say(error)}
      ondismiss={() => {
        error = null;
        refocus(() => toggle);
      }}
      testid="server-error"
    />
  {/if}

  {#if on && phase === 'failed' && server}
    {@const name = server.name}
    <div>
      <button
        type="button"
        class="btn btn-ink"
        data-testid="server-retry"
        aria-disabled={app.busy.has(`server:${name}`)}
        onclick={() => {
          // The button goes when this works, so the focus moves first.
          toggle?.focus();
          void app.reconnectServer(name);
        }}>{tr('Try again')}</button
      >
    </div>
  {/if}

  {#if tokenFor}
    {@const { name, to } = tokenFor}
    <form class="box" onsubmit={(e) => void saveToken(e, name, to)} data-testid="server-new-token">
      <label class="field">{tr('Access token')} <input type="password" bind:value={token} autocomplete="off" data-testid="ready-token" /></label>
      <div><button type="submit" class="btn btn-ink" data-testid="server-token-save" aria-disabled={busy}>{tr('Save')}</button></div>
    </form>
  {:else if needsSignIn && server && status}
    <SignInBlock {app} name={server.name} {status} allowed={on} onerror={fail} {onnote} home={() => toggle} />
  {/if}

  {#if step?.at === 'install' && ready}
    {@const launcher = step.launcher}
    {@const how = install(launcher)}
    {@const made = ready}
    <div class="box sm" data-testid="ready-install">
      {#if 'command' in how}
        <p>{tr('It is started by {from}, which is not on this computer. Run this in a terminal to get it.', { from: launcher.from })}</p>
        <p class="command"><code class="mono">{how.command}</code> <CopyButton text={how.command} what={tr('Copy the command')} /></p>
      {:else}
        <p>{tr('It is started by {from}, which is not on this computer. {text}', { from: launcher.from, text: how.text })}</p>
      {/if}
      <div class="actions">
        <button type="button" class="btn btn-ink" data-testid="ready-look-again" aria-disabled={app.busy.has('find-program')} onclick={() => lookAgain(made)}>{tr('Look again')}</button>
        <button type="button" class="btn btn-outline" data-testid="ready-cancel" onclick={cancel}>{tr('Cancel')}</button>
      </div>
    </div>
  {:else if step?.at === 'token' && ready?.kind === 'address' && ready.token}
    {@const made = ready}
    <form class="box sm" onsubmit={(e) => withToken(e, made)} data-testid="ready-token-form">
      <p>{tr('What the AI writes in its calls is sent to this address:')} <code class="mono">{ready.url}</code></p>
      <label class="field">{`${ready.token.label} `}<input type="password" bind:value={token} autocomplete="off" data-testid="ready-token" /></label>
      <p class="muted">{tr("The token is stored unprotected in Galamay's data folder, in mcp-servers.json.")}</p>
      {#if !asks}<p>{tr('In Bypass they run without asking.')}</p>{/if}
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="ready-connect" aria-disabled={busy}>{tr('Turn on')}</button>
        <button type="button" class="btn btn-outline" data-testid="ready-cancel" onclick={cancel}>{tr('Cancel')}</button>
      </div>
    </form>
  {:else if step?.at === 'confirm' && ready?.kind === 'program'}
    {@const program = step.program}
    {@const made = ready}
    {@const gets = Object.entries(ready.env ?? {}).map(([k, v]) => `${k}=${v}`).join(' ')}
    <Confirm question={tr('Turn on {title}?', { title: ready.title })} confirmLabel={tr('Turn on')} {busy} testid="ready-confirm" onconfirm={() => void add(made, program)} oncancel={cancel}>
      <p>
        {tr('Galamay will start this program with your rights each time it runs.')}
        {ready.launcher ? tr('It downloads the server from the internet, and newer versions of it later.') : ''}
      </p>
      <p class="sm line" data-testid="ready-command"><PathText value={program} max={100000} /> <code class="mono">{ready.args.join(' ')}</code></p>
      {#if gets}<p class="sm"><Tr text={'It also gets: {names}'}>{#snippet names()}<code class="mono">{gets}</code>{/snippet}</Tr></p>{/if}
      <p>{`${tr('Its tools are not limited to your folders, and what they do cannot be undone here.')} ${asks ? '' : tr('In Bypass they run without asking.')}`.trim()}</p>
      {#if ready.note}<p>{ready.note}</p>{/if}
    </Confirm>
  {/if}

  <details bind:this={details}>
    <summary class="sm strong" data-testid="server-details">{tr('Details')}</summary>
    <div class="more">
      {#if ready}
        <p class="sm muted">{tr('Made by {maker}. Galamay does not control it.', { maker: ready.maker })}</p>
      {/if}

      {#if transport?.kind === 'stdio'}
        {@const args = transport.args}
        {@const envNames = Object.keys(transport.env).filter((k) => k !== '')}
        <p class="sm"><Tr text={'Program: {path}'}>{#snippet path()}<PathText value={transport.program} />{/snippet}</Tr></p>
        {#if args.length > 0}
          <p class="sm line"><Tr text={'Arguments: {list}'}>{#snippet list()}{#each args as a, i (i)}{i > 0 ? ' ' : ''}<code class="mono"><SafeText value={a} max={400} /></code>{/each}{/snippet}</Tr></p>
        {/if}
        {#if transport.cwd}
          {@const cwd = transport.cwd}
          <p class="sm" data-testid="server-folder"><Tr text={'Starts in: {path}'}>{#snippet path()}<PathText value={cwd} />{/snippet}</Tr></p>
        {/if}
        {#if envNames.length > 0}
          <p class="sm"><Tr text={'Environment (values hidden): {names}'}>{#snippet names()}<SafeText value={envNames.join(', ')} max={600} />{/snippet}</Tr></p>
        {/if}
      {:else if transport}
        {@const headerNames = Object.keys(transport.headers)}
        <p class="sm"><Tr text={'Address: {address}'}>{#snippet address()}<SafeText value={transport.url} max={400} />{/snippet}</Tr></p>
        {#if headerNames.length > 0}
          <p class="sm"><Tr text={'Headers (values hidden): {names}'}>{#snippet names()}<SafeText value={headerNames.join(', ')} max={600} />{/snippet}</Tr></p>
        {/if}
      {/if}
      {#if ready && !server}
        {#if ready.kind === 'program'}
          {@const runs = `${ready.program} ${ready.args.join(' ')}`}
          <p class="sm line"><Tr text={'It runs: {command}'}>{#snippet command()}<code class="mono">{runs}</code>{/snippet}</Tr></p>
        {:else}
          {@const url = ready.url}
          <p class="sm"><Tr text={'Address: {address}'}>{#snippet address()}<code class="mono">{url}</code>{/snippet}</Tr></p>
        {/if}
      {/if}

      {#if status?.server_name}
        <p class="sm muted"><Tr text={'It calls itself {name}'}>{#snippet name()}<SafeText value={`${status.server_name} ${status.server_version}`.trim()} max={200} />{/snippet}</Tr></p>
      {/if}
      {#if status?.error && phase === 'failed'}
        {@const failure = status.error}
        <p class="sm" data-testid="server-why"><Tr text={'What went wrong: {why}'}>{#snippet why()}<SafeText value={say(failure)} max={400} />{/snippet}</Tr></p>
      {/if}

      {#if ready}
        {#if ready.steps.length > 0}
          <ol class="steps sm">
            {#each ready.steps as s (s.text)}
              <li>
                <p>{s.text}</p>
                {#if s.command}<p class="command"><code class="mono">{s.command}</code> <CopyButton text={s.command} what={tr('Copy the command')} /></p>{/if}
              </li>
            {/each}
          </ol>
        {/if}
        {#if ready.note}<p class="sm muted">{ready.note}</p>{/if}
        <p class="sm command"><Tr text={'Ask in your chat, for example: {question}'}>{#snippet question()}<q>{ready.ask}</q>{/snippet}</Tr> <CopyButton text={ready.ask} what={tr('Copy the example')} /></p>
      {/if}

      {#if server}
        {#if asks}
          <fieldset class="rule sm" data-testid="server-rule" data-rule={server.rule}>
            <legend class="strong sm">{tr('When the AI calls its tools')}</legend>
            {#each RULES as r (r.value)}
              <label
                ><input type="radio" name={`${uid}-rule`} value={r.value} data-testid={`server-rule-${r.value}`} checked={server.rule === r.value} aria-disabled={busy} onchange={(e) => pickRule(e, server, r.value)} />{` ${r.label}`}</label
              >
            {/each}
            <span class="muted" data-testid="server-rule-detail">{RULES.find((r) => r.value === server.rule)?.detail}</span>
          </fieldset>
        {:else}
          <label class="choice-line sm"
            ><input type="checkbox" data-testid="server-block" checked={server.rule === 'block'} aria-disabled={busy} onchange={(e) => blockBox(e, server)} /> {tr('Block: never start it, and refuse every call')}</label
          >
        {/if}
        {#if ruling}
          <Confirm
            question={tr('Let {name} run without asking in Auto mode?', { name: server.name })}
            confirmLabel={tr('Allow in Auto mode')}
            {busy}
            testid="server-rule-confirm"
            onconfirm={() => void allowServer(server.name)}
            oncancel={() => {
              ruling = false;
              focusOn('server-rule-allow');
            }}
          >
            {tr('In Auto mode every call of its tools will run without your approval. Galamay cannot limit them to your folders or undo them.')}
          </Confirm>
        {/if}

        {#if status && (!needsSignIn || asksToken) && server.transport.kind !== 'stdio' && (status.sign_in.state !== 'not_needed' || status.sign_in.stored)}
          <SignInBlock {app} name={server.name} {status} allowed={on} onerror={fail} {onnote} home={() => toggle} />
        {/if}

        {#if status && status.tools.length > 0}
          <ul class="tools" data-testid="server-tools">
            {#each status.tools as t, place (t.name)}
              <li class="one" data-testid="server-tool" data-tool={t.name}>
                <code class="mono sm">{t.call_name}</code>
                {#if t.description}<p class="sm"><Tr text={'The server says: {words}'}>{#snippet words()}<SafeText value={t.description} max={1000} />{/snippet}</Tr></p>{/if}
                {#if t.read_only || t.says_destructive}
                  <p class="sm muted">
                    {t.read_only ? tr('The server says it only reads.') : ''}
                    {t.says_destructive ? tr('The server says it may destroy something.') : ''}
                  </p>
                {/if}
                {#if allowing === t.name}
                  <Confirm
                    question={tr('Let {name} run without asking?', { name: t.call_name })}
                    confirmLabel={tr('Allow without asking')}
                    {busy}
                    testid="tool-allow-confirm"
                    onconfirm={() => void allowTool(server.name, t, place)}
                    oncancel={() => {
                      allowing = null;
                      allowBox(place);
                    }}
                  >
                    {tr('Its calls then run without your approval in every approval mode. They are not limited to your folders and cannot be undone.')}
                  </Confirm>
                {:else}
                  <div class="switches sm">
                    <label
                      ><input
                        type="checkbox"
                        data-testid="tool-enabled"
                        checked={t.enabled}
                        aria-disabled={busy}
                        onchange={(e) => flipTool(server.name, t, e)}
                      /> {tr('On')}</label
                    >
                    {#if asks}
                      <label><input type="checkbox" data-testid="tool-allow" checked={t.allow} disabled={!t.enabled} aria-disabled={busy} onchange={(e) => toggleAllow(server.name, t, e)} /> {tr('Allow without asking')}</label>
                    {/if}
                  </div>
                {/if}
              </li>
            {/each}
          </ul>
          {#if status.skipped.length > 0}
            <p class="sm muted"><Tr text={'Left out: {list}'}>{#snippet list()}{#each status.skipped as k, i (i)}<SafeText value={say(k)} max={300} />{i < status.skipped.length - 1 ? '; ' : ''}{/each}{/snippet}</Tr></p>
          {/if}
        {/if}

        {#if editing}
          <ServerForm
            {app}
            {server}
            {servers}
            ondone={edited}
            oncancel={() => {
              editing = false;
              focusOn('server-edit');
            }}
          />
        {:else if removing}
          <Confirm question={tr('Remove {name}?', { name: server.name })} confirmLabel={tr('Remove')} {busy} testid="server-remove-confirm" onconfirm={() => void remove(server.name)} oncancel={keep}>
            {tr('Its settings, any token among them, are deleted, and the AI can no longer call its tools.')}
          </Confirm>
        {:else}
          <div class="actions">
            <button type="button" class="btn btn-outline" data-testid="server-edit" aria-disabled={busy} onclick={edit}>{tr('Edit by hand')}</button>
            <button type="button" class="btn btn-outline" data-testid="server-remove" aria-disabled={busy} onclick={askRemove}>{tr('Remove')}</button>
          </div>
        {/if}
      {/if}
    </div>
  </details>
</li>

<style>
  .tool {
    display: flex;
    flex-direction: column;
    gap: var(--gm-space-3);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  /* A card that is open for reading, or shows a question, takes the whole row. */
  .tool:has(details[open]),
  .tool:has(:global(.confirm)) {
    grid-column: 1 / -1;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-3);
  }

  .name {
    margin: 0;
    min-width: 0;
    font-size: var(--gm-size-lg);
    line-height: var(--gm-leading-lg);
  }

  /* One switch: a track with a knob that sits at the right when it is on. */
  .head input.switch {
    display: inline-flex;
    justify-content: flex-start;
    align-items: center;
    flex: none;
    width: 44px;
    height: 24px;
    margin: 0;
    padding: 2px;
    border-radius: var(--gm-radius-md);
  }

  .head input.switch::before {
    content: '';
    width: 16px;
    height: 16px;
    border-radius: var(--gm-radius-sm);
    background: var(--gm-line-strong);
    mask: none;
    transition: margin var(--gm-dur-tap) var(--gm-ease-reach);
  }

  .head input.switch:checked::before {
    margin-left: auto;
    background: var(--gm-bg);
  }

  .tool :global(.confirm .detail),
  .box,
  .field,
  .more {
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .box,
  .field {
    max-width: 560px;
  }

  .field {
    gap: var(--gm-space-1);
  }

  summary {
    cursor: pointer;
    min-height: var(--gm-hit-min);
    display: list-item;
    align-content: center;
    width: fit-content;
  }

  summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .more {
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .command code,
  .line code {
    padding: var(--gm-space-1) var(--gm-space-2);
    border-radius: var(--gm-radius-sm);
    background: var(--gm-sunk);
  }

  .steps {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
    padding-left: 1.5em;
  }

  .tools {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .one {
    display: grid;
    gap: var(--gm-space-2);
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .actions,
  .switches {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
  }

  .switches label,
  .choice-line {
    display: flex;
    gap: var(--gm-space-2);
    align-items: center;
  }

  .rule {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2) var(--gm-space-3);
    align-items: center;
  }

  .rule legend {
    float: left;
    margin-right: var(--gm-space-3);
    padding: 0;
  }

  .rule label {
    display: flex;
    gap: var(--gm-space-2);
    align-items: center;
  }
</style>

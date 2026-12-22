<script lang="ts">
  // Tool servers: programs on this computer or addresses whose tools the AI
  // may call (protocol section 6, "Connected servers"). Every change is
  // saved as a whole set, which the engine checks first. A server's own
  // words (its name for itself, its tools' descriptions) are shown as its
  // words, in plain text.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { McpConfig, ServerConfig, ServerRule, ServerStatus, ServerTool, SignInPlan, PlanHost } from '../lib/types.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import HostName from '../lib/components/HostName.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import ReadyServers from './ReadyServers.svelte';
  import { refocus } from '../lib/focus.ts';
  import { isBareProgramName, isFullPath, plural, programNotFullPath, serverAddress, startFolderNotFullPath } from '../lib/text.ts';
  import { onMount } from 'svelte';
  import { tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  onMount(() => {
    void app.loadServers();
  });

  const START_SENTENCE = 'Galamay will start this program with your rights each time it runs.';
  const ALLOW_TEXT =
    'Its calls then run without your approval in every approval mode. They are not limited to your folders and cannot be undone.';
  const RULES: readonly { value: ServerRule; label: string; detail: string }[] = [
    { value: 'ask', label: 'Ask', detail: 'Every call of its tools asks you first.' },
    {
      value: 'allow',
      label: 'Allow',
      detail: 'Its tools run without asking in Auto mode. In Manual and Accept edits they still ask. A tool you switched off stays off.',
    },
    { value: 'block', label: 'Block', detail: 'Galamay does not start it, the AI is not told about its tools, and any call is refused.' },
  ];
  const ALLOW_RULE_TEXT =
    'In Auto mode every call of its tools will run without your approval. Galamay cannot limit them to your folders or undo them.';
  const TOKEN_NOTE = "The token is stored unprotected in Galamay's data folder, in mcp-servers.json.";

  const config = $derived<McpConfig>(app.mcpConfig ?? { servers: [] });
  const busy = $derived(app.busy.has('servers'));
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let removing = $state<string | null>(null);
  let allowing = $state<{ server: string; tool: string } | null>(null);
  let openTools = $state<string | null>(null);
  /** A server whose rule is about to become Allow, waiting for the answer. */
  let ruling = $state<string | null>(null);

  // ---- the form --------------------------------------------------------
  interface Form {
    /** The name it had, when editing. */
    was: string | null;
    name: string;
    kind: 'stdio' | 'http';
    program: string;
    args: string;
    cwd: string;
    env: string;
    url: string;
    token: string;
    callSecs: string;
  }
  let form = $state<Form | null>(null);
  let askStart = $state<ServerConfig | null>(null);

  // ---- finding a program typed by name alone --------------------------
  /** What the last look-up gave, and for which name. Shown only while the field still holds that name. */
  let looked = $state<{ name: string; path: string | null; failed: string | null } | null>(null);
  const bareName = $derived(form?.kind === 'stdio' && isBareProgramName(form.program) ? form.program.trim() : null);
  const finding = $derived(app.busy.has('find-program'));
  const lookedNow = $derived(looked !== null && looked.name === bareName ? looked : null);

  async function findIt(): Promise<void> {
    const name = bareName;
    if (name === null) return;
    const r = await app.findProgram(name);
    looked = r.ok ? { name, path: r.path, failed: null } : { name, path: null, failed: r.error.message };
  }

  /** Puts the found path in the field. Nothing is saved until Save. */
  function useFound(): void {
    if (form && lookedNow?.path != null) {
      form.program = lookedNow.path;
      error = null;
    }
    looked = null;
  }
  let addButton = $state<HTMLButtonElement | null>(null);

  function blank(): Form {
    return { was: null, name: '', kind: 'stdio', program: '', args: '', cwd: '', env: '', url: '', token: '', callSecs: '120' };
  }

  function edit(s: ServerConfig): void {
    const t = s.transport;
    const auth = t.kind !== 'stdio' ? (t.headers['Authorization'] ?? '') : '';
    form = {
      was: s.name,
      name: s.name,
      kind: t.kind === 'stdio' ? 'stdio' : 'http',
      program: t.kind === 'stdio' ? t.program : '',
      args: t.kind === 'stdio' ? t.args.join('\n') : '',
      cwd: t.kind === 'stdio' ? (t.cwd ?? '') : '',
      env: t.kind === 'stdio' ? Object.entries(t.env).map(([k, v]) => `${k}=${v}`).join('\n') : '',
      url: t.kind !== 'stdio' ? t.url : '',
      token: auth.startsWith('Bearer ') ? auth.slice(7) : '',
      callSecs: String(s.call_secs),
    };
    error = null;
  }

  function lines(s: string): string[] {
    return s.split(/\r?\n/u).filter((l) => l.trim() !== '');
  }

  /** The server the form describes, or a sentence saying what is wrong. */
  function fromForm(f: Form): ServerConfig | string {
    const name = f.name.trim();
    if (!/^[a-z][a-z0-9_-]{0,23}$/u.test(name)) {
      return 'A name is 1 to 24 small letters, digits, - or _, starting with a letter, such as github.';
    }
    if (config.servers.some((s) => s.name === name && s.name !== f.was)) return 'Another server has that name.';
    const secs = Number(f.callSecs);
    if (!Number.isInteger(secs) || secs < 1 || secs > 3600) return 'The time limit per call is a whole number of seconds from 1 to 3,600.';
    const old = config.servers.find((s) => s.name === f.was);
    if (f.kind === 'stdio') {
      if (f.program.trim() === '') return 'Type the full path of the program.';
      if (!isFullPath(f.program.trim())) return programNotFullPath();
      if (f.cwd.trim() !== '' && !isFullPath(f.cwd.trim())) return startFolderNotFullPath();
      const env: Record<string, string> = {};
      for (const l of lines(f.env)) {
        const at = l.indexOf('=');
        if (at <= 0) return `Each environment entry is NAME=value; this one is not: ${l}`;
        env[l.slice(0, at).trim()] = l.slice(at + 1);
      }
      const cwd = f.cwd.trim();
      return {
        name,
        enabled: old?.enabled ?? true,
        transport: { kind: 'stdio', program: f.program.trim(), args: lines(f.args), ...(cwd ? { cwd } : {}), env },
        tools: old?.tools ?? {},
        call_secs: secs,
        rule: old?.rule ?? 'ask',
      };
    }
    if (f.url.trim() === '') return 'Type the address of the server, starting with https:// or wss://.';
    const reach = serverAddress(f.url);
    if ('error' in reach) return reach.error;
    const headers: Record<string, string> = old && old.transport.kind !== 'stdio' ? { ...old.transport.headers } : {};
    if (f.token.trim() === '') delete headers['Authorization'];
    else headers['Authorization'] = `Bearer ${f.token.trim()}`;
    return { name, enabled: old?.enabled ?? true, transport: { kind: reach.kind, url: f.url.trim(), headers }, tools: old?.tools ?? {}, call_secs: secs, rule: old?.rule ?? 'ask' };
  }

  /** Whether saving this starts a program that was not set to start before. */
  function startsNewProgram(s: ServerConfig, was: string | null): boolean {
    if (s.transport.kind !== 'stdio') return false;
    const old = config.servers.find((x) => x.name === was);
    return !old || JSON.stringify(old.transport) !== JSON.stringify(s.transport);
  }

  function submit(e: SubmitEvent): void {
    e.preventDefault();
    if (!form) return;
    const s = fromForm(form);
    if (typeof s === 'string') {
      error = s;
      return;
    }
    error = null;
    if (startsNewProgram(s, form.was)) askStart = s;
    else void save(s);
  }

  async function save(s: ServerConfig): Promise<void> {
    const was = form?.was ?? null;
    const servers = was === null ? [...config.servers, s] : config.servers.map((x) => (x.name === was ? s : x));
    const r = await app.saveServers({ servers });
    askStart = null;
    if (r.ok) {
      note = was === null ? `Server ${s.name} added.` : `Server ${s.name} changed.`;
      form = null;
      refocus(() => addButton);
    } else {
      error = r.error.message;
    }
  }

  // ---- signing in to a server ------------------------------------------
  /** The sign-in shown and waiting for the user's yes. */
  let planned = $state<{ server: string; plan: SignInPlan } | null>(null);
  let clientId = $state('');
  let clientSecret = $state('');

  const HOST_ROLE: Record<PlanHost['role'], string> = {
    issuer: 'The account service:',
    tokens: 'Gives Galamay the access:',
    registration: 'Registers Galamay:',
    sign_out: 'Ends the sign-in:',
  };

  /** A declared resource in three parts, so that its host is shown whole like any other. */
  function addressParts(address: string): { start: string; host: string; rest: string } {
    const m = /^([a-z]+:\/\/)([^/?#]+)(.*)$/is.exec(address);
    return { start: m?.[1] ?? '', host: m?.[2] ?? '', rest: m ? (m[3] ?? '') : address };
  }

  async function prepare(name: string): Promise<void> {
    error = null;
    note = null;
    const r = await app.prepareSignIn(name);
    if (!r.ok) {
      error = r.error.message;
      return;
    }
    clientId = r.plan.client_id;
    clientSecret = '';
    planned = { server: name, plan: r.plan };
  }

  async function openBrowser(name: string, plan: SignInPlan): Promise<void> {
    if (!plan.registers && clientId.trim() === '') {
      error = 'Type the client ID the service gave you.';
      return;
    }
    const [id, secret] = [clientId, clientSecret];
    planned = null;
    clientSecret = '';
    // The button pressed named the hosts that are apart, when there are any.
    const r = await app.startSignIn(name, id, secret, plan.apart.length > 0);
    error = r.ok ? null : r.error.message;
  }

  async function cancelSignIn(name: string): Promise<void> {
    const r = await app.cancelSignIn(name);
    error = r.ok ? null : r.error.message;
  }

  async function signOut(name: string): Promise<void> {
    const r = await app.signOutServer(name);
    if (r.ok) {
      error = null;
      note = r.note ?? `Signed out of ${name}.`;
    } else {
      error = r.error.message;
    }
  }

  // ---- changes to a listed server ---------------------------------------
  async function change(name: string, f: (s: ServerConfig) => ServerConfig, done: string): Promise<void> {
    const r = await app.saveServers({ servers: config.servers.map((s) => (s.name === name ? f(s) : s)) });
    if (r.ok) {
      error = null;
      note = done;
    } else {
      error = r.error.message;
    }
  }

  /** Sets the rule for a whole server; only a rule that lets calls run without asking is confirmed first. */
  function setRule(name: string, rule: ServerRule): void {
    if (rule === 'allow') {
      ruling = name;
      return;
    }
    void change(name, (s) => ({ ...s, rule }), rule === 'block' ? `${name} is blocked. Its tools are no longer offered to the AI.` : `${name} asks before each call.`);
  }

  function setTool(name: string, tool: string, set: Partial<{ enabled: boolean; allow: boolean }>, done: string): Promise<void> {
    return change(
      name,
      (s) => {
        const was = s.tools[tool] ?? { enabled: true, allow: false };
        return { ...s, tools: { ...s.tools, [tool]: { ...was, ...set } } };
      },
      done,
    );
  }

  async function remove(name: string): Promise<void> {
    const r = await app.saveServers({ servers: config.servers.filter((s) => s.name !== name) });
    removing = null;
    if (r.ok) {
      error = null;
      note = `Server ${name} removed. Its tools are no longer offered to the AI.`;
      refocus(() => addButton);
    } else {
      error = r.error.message;
    }
  }

  function statusOf(name: string): ServerStatus | undefined {
    return app.servers?.find((s) => s.name === name);
  }

  function stateWord(s: ServerStatus | undefined): string {
    if (!s) return 'Not known yet';
    switch (s.state) {
      case 'ready':
        return 'Connected';
      case 'connecting':
        return 'Connecting';
      case 'failed':
        return 'Failed';
      case 'off':
        return 'Off';
      case 'blocked':
        return 'Blocked';
      case 'sign_in':
        return 'Sign-in needed';
    }
  }

  function toggleAllow(server: string, t: ServerTool, e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    box.checked = t.allow;
    if (t.allow) void setTool(server, t.name, { allow: false }, `${t.call_name} asks before each call again.`);
    else allowing = { server, tool: t.name };
  }
</script>

<section aria-labelledby="servers-title" class="screen">
  <h1 id="servers-title" class="display d2">{tr('Tool servers')}</h1>
  <p class="lg explain">
    {tr('A tool server is a program on this computer, or an address, that offers the AI more tools. Galamay does not control what those tools do: it cannot limit them to your folders or undo them.')}
  </p>

  {#if app.serversError}<Alert kind="failed" text={app.serversError} testid="servers-load-error" />{/if}
  {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="servers-error" />{/if}
  {#if note && !error}<Alert kind="done" text={note} ondismiss={() => (note = null)} testid="servers-note" />{/if}

  {#if config.servers.length === 0}
    <p class="muted" data-testid="servers-empty">{tr('No tool servers yet. Pick one below, or add your own.')}</p>
  {:else}
    <ul class="list" data-testid="server-list">
      {#each config.servers as s (s.name)}
        {@const st = statusOf(s.name)}
        <li class="card server reach" data-testid="server-row" data-name={s.name} data-state={st?.state ?? 'unknown'}>
          <div class="head">
            <span class="strong">{s.name}</span>
            <span class="sm" data-testid="server-state"
              >{stateWord(st)}{#if st?.state === 'failed' && st.error}: <SafeText value={st.error} max={400} />{/if}</span
            >
            {#if st && st.state === 'ready'}<span class="sm muted" data-testid="server-tool-count">{plural(st.tools.length, 'tool', 'tools')}</span>{/if}
          </div>
          <p class="sm muted">
            {#if s.transport.kind === 'stdio'}
              Program: <PathText value={s.transport.program} />
            {:else}
              Address: <SafeText value={s.transport.url} max={400} />
            {/if}
            {#if st?.server_name}. It calls itself <SafeText value={`${st.server_name} ${st.server_version}`.trim()} max={200} />{/if}
          </p>

          <fieldset class="rule sm" disabled={busy} data-testid="server-rule" data-rule={s.rule}>
            <legend class="strong sm">{tr('When the AI calls its tools')}</legend>
            {#each RULES as r (r.value)}
              <label
                ><input
                  type="radio"
                  name={`rule-${s.name}`}
                  value={r.value}
                  data-testid={`server-rule-${r.value}`}
                  checked={s.rule === r.value}
                  onchange={(e) => {
                    // The buttons show the rule in force until it is saved.
                    for (const b of e.currentTarget.closest('fieldset')?.querySelectorAll('input') ?? []) {
                      b.checked = b.value === s.rule;
                    }
                    setRule(s.name, r.value);
                  }}
                /> {r.label}</label
              >
            {/each}
            <span class="muted" data-testid="server-rule-detail">{RULES.find((r) => r.value === s.rule)?.detail}</span>
          </fieldset>
          {#if ruling === s.name}
            <Confirm
              question={`Let ${s.name} run without asking in Auto mode?`}
              confirmLabel={tr('Allow in Auto mode')}
              {busy}
              testid="server-rule-confirm"
              onconfirm={() => {
                ruling = null;
                void change(s.name, (x) => ({ ...x, rule: 'allow' }), `${s.name} now runs without asking in Auto mode.`);
              }}
              oncancel={() => (ruling = null)}
            >
              {ALLOW_RULE_TEXT}
            </Confirm>
          {/if}

          {#if s.transport.kind !== 'stdio' && st && (st.sign_in.state !== 'not_needed' || st.sign_in.stored)}
            {@const signIn = st.sign_in}
            {@const signing = app.busy.has(`sign-in:${s.name}`)}
            <div class="signin sm" data-testid="server-sign-in" data-state={signIn.state}>
              <p data-testid="sign-in-state">
                {#if signIn.state === 'needed'}
                  {tr('Sign-in needed: the server turned Galamay away. If you gave it a token, check that too.')}
                {:else if signIn.state === 'waiting'}
                  Waiting for the browser. Sign in at <HostName value={signIn.host} />, then come back. Galamay waits 5 minutes.
                {:else if signIn.state === 'signed_in'}
                  Signed in at <HostName value={signIn.host} />.
                  {#if signIn.scopes.length > 0}Allowed: <SafeText value={signIn.scopes.join(', ')} max={600} />.{/if}
                {:else if signIn.state === 'failed'}
                  Sign-in failed: <SafeText value={signIn.error ?? 'no reason was given'} max={1200} />
                {:else}
                  {tr('A sign-in is kept.')}
                {/if}
              </p>
              {#if planned?.server === s.name}
                {@const plan = planned.plan}
                {@const apart = plan.apart.length > 0}
                <Confirm
                  question={`Sign in to ${s.name}?`}
                  confirmLabel={apart ? 'Open the page anyway' : 'Open the browser'}
                  risky={apart}
                  busy={signing}
                  testid="sign-in-confirm"
                  onconfirm={() => void openBrowser(s.name, plan)}
                  oncancel={() => (planned = null)}
                >
                  {#if apart}
                    <Alert kind="note" testid="sign-in-apart">
                      The page is on <HostName value={plan.host} />, but the access goes to {#each plan.apart as h, i (h)}{i > 0 ? ' and ' : ''}<HostName
                          value={h}
                        />{/each}. Go on only if you know that they belong together. A hostile server can use this to get into your account at <HostName
                        value={plan.host}
                      />.
                    </Alert>
                  {/if}
                  <p data-testid="sign-in-host">{tr('You will sign in at')} <HostName value={plan.host} />.</p>
                  {#if plan.other_host}
                    <p data-testid="sign-in-other-host">
                      This is not the server's own host (<HostName value={plan.server_host} />). Go on only if you expect this server to use it.
                    </p>
                  {/if}
                  {#if plan.other_hosts.length > 0}
                    <ul class="hosts" data-testid="sign-in-hosts">
                      {#each plan.other_hosts as o (o.role)}
                        <li>{HOST_ROLE[o.role]} <HostName value={o.host} /></li>
                      {/each}
                    </ul>
                  {/if}
                  {#if plan.resource_wider}
                    {@const wider = addressParts(plan.resource_wider)}
                    <p data-testid="sign-in-wider">
                      This access is valid for all of {wider.start}{#if wider.host}<HostName value={wider.host} />{/if}<SafeText value={wider.rest} max={2000} />,
                      not only for this server.
                    </p>
                  {/if}
                  {#if plan.scopes.length > 0}<p>Galamay asks for: <SafeText value={plan.scopes.join(', ')} max={600} /></p>{/if}
                  {#if !plan.registers}
                    <p data-testid="sign-in-register">
                      This service does not register programs by itself. Register Galamay there with the redirect address
                      <code class="mono"><SafeText value={plan.redirect_address} max={200} /></code> (any port), then type the client ID it gives.
                    </p>
                  {/if}
                  <label
                    >{plan.registers ? 'Client ID (only if the service gave you one)' : 'Client ID'}
                    <input type="text" bind:value={clientId} data-testid="sign-in-client-id" autocomplete="off" /></label
                  >
                  <label
                    >{tr('Client secret (only if it has one)')}
                    <input type="password" bind:value={clientSecret} data-testid="sign-in-client-secret" autocomplete="off" /></label
                  >
                  <p>{tr("The tokens of a sign-in are stored unprotected in Galamay's data folder, in mcp-signin.json.")}</p>
                </Confirm>
              {:else}
                <div class="actions">
                  {#if signIn.state === 'waiting'}
                    <button type="button" class="btn btn-outline" data-testid="sign-in-cancel" disabled={signing} onclick={() => void cancelSignIn(s.name)}
                      >{tr('Cancel sign-in')}</button
                    >
                  {:else}
                    {#if signIn.state !== 'signed_in' && s.enabled && s.rule !== 'block'}
                      <button type="button" class="btn btn-ink" data-testid="sign-in" disabled={signing} onclick={() => void prepare(s.name)}
                        >{tr('Sign in')}</button
                      >
                    {/if}
                    {#if signIn.stored}
                      <button type="button" class="btn btn-outline" data-testid="sign-out" disabled={signing} onclick={() => void signOut(s.name)}
                        >{tr('Sign out')}</button
                      >
                    {/if}
                  {/if}
                </div>
              {/if}
            </div>
          {/if}

          {#if removing === s.name}
            <Confirm
              question={`Remove ${s.name}?`}
              confirmLabel={tr('Remove')}
              {busy}
              testid="server-remove-confirm"
              onconfirm={() => void remove(s.name)}
              oncancel={() => (removing = null)}
            >
              {tr('Its settings, any token among them, are deleted, and the AI can no longer call its tools.')}
            </Confirm>
          {:else}
            <div class="actions">
              {#if st?.state === 'failed' || st?.state === 'sign_in'}
                <button type="button" class="btn btn-ink" data-testid="server-retry" disabled={app.busy.has(`server:${s.name}`)} onclick={() => void app.reconnectServer(s.name)}
                  >{tr('Try again')}</button
                >
              {/if}
              <button
                type="button"
                class="text-btn sm"
                data-testid="server-enable"
                disabled={busy}
                onclick={() => void change(s.name, (x) => ({ ...x, enabled: !x.enabled }), s.enabled ? `${s.name} is off.` : `${s.name} is on.`)}
                >{s.enabled ? 'Turn off' : 'Turn on'}</button
              >
              <button type="button" class="text-btn sm" data-testid="server-edit" disabled={busy} onclick={() => edit(s)}>{tr('Edit')}</button>
              <button type="button" class="btn btn-outline" data-testid="server-remove" disabled={busy} onclick={() => (removing = s.name)}>{tr('Remove')}</button>
              {#if st && st.tools.length > 0}
                <button type="button" class="text-btn sm" aria-expanded={openTools === s.name} data-testid="server-tools-toggle" onclick={() => (openTools = openTools === s.name ? null : s.name)}
                  >{openTools === s.name ? 'Hide tools' : 'Show tools'}</button
                >
              {/if}
            </div>
          {/if}

          {#if openTools === s.name && st}
            <ul class="tools" data-testid="server-tools">
              {#each st.tools as t (t.name)}
                <li class="tool" data-testid="server-tool" data-tool={t.name}>
                  <code class="mono sm">{t.call_name}</code>
                  {#if t.description}<p class="sm">The server says: <SafeText value={t.description} max={1000} /></p>{/if}
                  {#if t.read_only || t.destructive}
                    <p class="sm muted">
                      {t.read_only ? 'The server says it only reads.' : ''}
                      {t.destructive ? 'The server says it may destroy something.' : ''}
                    </p>
                  {/if}
                  {#if allowing?.server === s.name && allowing.tool === t.name}
                    <Confirm
                      question={`Let ${t.call_name} run without asking?`}
                      confirmLabel={tr('Allow without asking')}
                      {busy}
                      testid="tool-allow-confirm"
                      onconfirm={() => {
                        allowing = null;
                        void setTool(s.name, t.name, { allow: true }, `${t.call_name} now runs without asking.`);
                      }}
                      oncancel={() => (allowing = null)}
                    >
                      {ALLOW_TEXT}
                    </Confirm>
                  {:else}
                    <div class="switches sm">
                      <label
                        ><input
                          type="checkbox"
                          data-testid="tool-enabled"
                          checked={t.enabled}
                          disabled={busy}
                          onchange={() => void setTool(s.name, t.name, { enabled: !t.enabled }, t.enabled ? `${t.call_name} is off.` : `${t.call_name} is on.`)}
                        /> {tr('On')}</label
                      >
                      <label
                        ><input type="checkbox" data-testid="tool-allow" checked={t.allow} disabled={busy || !t.enabled} onchange={(e) => toggleAllow(s.name, t, e)} /> {tr('Allow without asking')}</label
                      >
                    </div>
                  {/if}
                </li>
              {/each}
            </ul>
            {#if st.skipped.length > 0}
              <p class="sm muted">Left out: {#each st.skipped as k, i (i)}<SafeText value={k} max={300} />{i < st.skipped.length - 1 ? '; ' : ''}{/each}</p>
            {/if}
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <!-- The form takes their place, so it opens right under the list its Edit buttons are in. -->
  {#if !form}<ReadyServers {app} />{/if}

  <h2 class="display d1">{tr('Any other tool server')}</h2>
  {#if form}
    <form class="card form" novalidate onsubmit={submit} data-testid="server-form">
      <h3 class="display d1">{form.was ? `Change ${form.was}` : 'Add a tool server'}</h3>
      <label>{tr('Name')} <input type="text" bind:value={form.name} data-testid="server-name" autocomplete="off" /></label>
      <fieldset class="kind">
        <legend class="strong sm">{tr('What it is')}</legend>
        <label><input type="radio" name="kind" value="stdio" bind:group={form.kind} data-testid="server-kind-stdio" /> {tr('A program on this computer')}</label>
        <label><input type="radio" name="kind" value="http" bind:group={form.kind} data-testid="server-kind-http" /> {tr('An address')}</label>
      </fieldset>
      {#if form.kind === 'stdio'}
        <label>{tr('Program (its full path)')} <input type="text" bind:value={form.program} data-testid="server-program" autocomplete="off" /></label>
        {#if bareName !== null}
          <div class="find" data-testid="server-find">
            {#if lookedNow?.path != null}
              <p class="sm" data-testid="server-found">
                <SafeText value={bareName} max={80} /> was found here: <PathText value={lookedNow.path} />
              </p>
              <p class="sm muted">{tr('Check that this is the program you mean. Nothing is saved until you choose Save.')}</p>
              <div class="actions">
                <button type="button" class="btn btn-outline" data-testid="server-found-use" onclick={useFound}>{tr('Use this path')}</button>
                <button type="button" class="btn btn-outline" data-testid="server-found-leave" onclick={() => (looked = null)}>{tr('Leave it as typed')}</button>
              </div>
            {:else}
              {#if lookedNow?.failed != null}
                <p class="sm" data-testid="server-find-failed"><SafeText value={lookedNow.failed} max={400} /></p>
              {:else if lookedNow}
                <p class="sm" data-testid="server-not-found">
                  No program named <SafeText value={bareName} max={80} /> was found in the folders of PATH. Type its full path.
                </p>
              {:else}
                <p class="sm muted">{tr('A name alone is not looked up when the server starts. Galamay can look for its full path now.')}</p>
              {/if}
              <div class="actions">
                <button type="button" class="btn btn-outline" data-testid="server-find-it" disabled={finding} onclick={() => void findIt()}>{tr('Find it')}</button>
              </div>
            {/if}
          </div>
        {/if}
        <label>{tr('Arguments, one per line')} <textarea rows="3" bind:value={form.args} data-testid="server-args"></textarea></label>
        <label>{tr('Folder it starts in (optional)')} <input type="text" bind:value={form.cwd} data-testid="server-cwd" autocomplete="off" /></label>
        <label
          >{tr('Environment entries, NAME=value, one per line')} <textarea rows="3" bind:value={form.env} data-testid="server-env"></textarea></label
        >
        <p class="sm muted">{tr("Environment entries are stored unprotected in Galamay's data folder, in mcp-servers.json.")}</p>
      {:else}
        <label>{tr('Address')} <input type="url" bind:value={form.url} data-testid="server-url" autocomplete="off" placeholder={tr('https:// or wss://')} /></label>
        <p class="sm muted" data-testid="server-url-note">{tr('A wss:// or ws:// address is reached over a WebSocket; the older HTTP with server-sent events is found by itself. http:// and ws:// work for this computer only.')}</p>
        <label>{tr('Token (optional)')} <input type="password" bind:value={form.token} data-testid="server-token" autocomplete="off" /></label>
        <p class="sm muted" data-testid="server-token-note">{TOKEN_NOTE}</p>
      {/if}
      <label>{tr('Time limit per call, in seconds')} <input type="number" min="1" max="3600" bind:value={form.callSecs} data-testid="server-call-secs" /></label>
      {#if askStart}
        <Confirm
          question={`Start ${askStart.name} as a tool server?`}
          confirmLabel={tr('Save and start it')}
          {busy}
          testid="server-start-confirm"
          onconfirm={() => askStart && void save(askStart)}
          oncancel={() => (askStart = null)}
        >
          <span data-testid="server-start-sentence">{START_SENTENCE}</span>
          {#if askStart.transport.kind === 'stdio'}<PathText value={askStart.transport.program} />{/if}
        </Confirm>
      {:else}
        <div class="actions">
          <button type="submit" class="btn btn-ink" data-testid="server-save" disabled={busy}>{tr('Save')}</button>
          <button type="button" class="btn btn-outline" data-testid="server-cancel" onclick={() => (form = null)}>{tr('Cancel')}</button>
        </div>
      {/if}
    </form>
  {:else}
    <div>
      <button type="button" class="btn btn-ink" data-testid="server-add" bind:this={addButton} disabled={app.mcpConfig === null} onclick={() => (form = blank())}
        >{tr('Add a tool server')}</button
      >
    </div>
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .explain {
    max-width: 760px;
  }

  .list,
  .tools {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .server,
  .tool,
  .form {
    display: grid;
    gap: var(--gm-space-3);
  }

  .tool {
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .head,
  .actions,
  .switches {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-4);
  }

  .signin,
  .signin label {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
    overflow-wrap: anywhere;
  }

  .hosts {
    margin: 0;
    padding: 0;
    list-style: none;
    overflow-wrap: anywhere;
  }

  .find {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
    overflow-wrap: anywhere;
  }

  .form label {
    display: grid;
    gap: var(--gm-space-1);
    max-width: 760px;
  }

  .kind {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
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

  .rule label,
  .kind label,
  .switches label {
    display: flex;
    gap: var(--gm-space-2);
    align-items: center;
  }
</style>

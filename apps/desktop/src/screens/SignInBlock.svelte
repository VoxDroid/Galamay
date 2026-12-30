<script lang="ts">
  // Signing in to a tool server: where the sign-in goes is shown before the
  // browser opens, and nothing opens without the user's yes (protocol
  // section 6, "Connected servers").
  import type { AppState } from '../lib/state.svelte.ts';
  import { refocus } from '../lib/focus.ts';
  import type { PlanHost, ServerStatus, SignInPlan } from '../lib/types.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import HostName from '../lib/components/HostName.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trc } from '../generated/i18n/tr.ts';

  let {
    app,
    name,
    status,
    allowed,
    onerror,
    onnote,
    home,
  }: {
    app: AppState;
    name: string;
    status: ServerStatus;
    /** The server is on and not blocked, so a sign-in to it may start. */
    allowed: boolean;
    onerror: (message: string | null) => void;
    onnote: (message: string) => void;
    /** Where the focus goes when there is no button left here. */
    home: () => HTMLElement | null;
  } = $props();

  let root = $state<HTMLDivElement | null>(null);
  /** Keeps the focus by what was just done. */
  const back = (): void => refocus(() => (root?.isConnected ? root.querySelector('button') : null) ?? home());

  const signIn = $derived(status.sign_in);
  const signing = $derived(app.busy.has(`sign-in:${name}`));
  /** The sign-in shown and waiting for the user's yes. */
  let planned = $state<SignInPlan | null>(null);
  let clientId = $state('');
  let clientSecret = $state('');

  const HOST_ROLE: Record<PlanHost['role'], string> = {
    issuer: tr('The account service:'),
    tokens: tr('Gives Galamay the access:'),
    registration: tr('Registers Galamay:'),
    sign_out: tr('Ends the sign-in:'),
  };

  /** A declared resource in three parts, so that its host is shown whole like any other. */
  function addressParts(address: string): { start: string; host: string; rest: string } {
    const m = /^([a-z]+:\/\/)([^/?#]+)/i.exec(address);
    const [start, host] = [m?.[1] ?? '', m?.[2] ?? ''];
    return { start, host, rest: address.slice(start.length + host.length) };
  }

  async function prepare(): Promise<void> {
    if (signing) return;
    onerror(null);
    const r = await app.prepareSignIn(name);
    if (!r.ok) {
      onerror(r.error.message);
      return;
    }
    clientId = r.plan.client_id;
    clientSecret = '';
    planned = r.plan;
  }

  async function openBrowser(plan: SignInPlan): Promise<void> {
    if (!plan.registers && clientId.trim() === '') {
      onerror(tr('Type the client ID the service gave you.'));
      return;
    }
    const [id, secret] = [clientId, clientSecret];
    planned = null;
    clientSecret = '';
    // The button pressed named the hosts that are apart, when there are any.
    const r = await app.startSignIn(name, id, secret, plan.apart.length > 0);
    onerror(r.ok ? null : r.error.message);
    back();
  }

  async function cancel(): Promise<void> {
    if (signing) return;
    const r = await app.cancelSignIn(name);
    onerror(r.ok ? null : r.error.message);
    back();
  }

  async function signOut(): Promise<void> {
    if (signing) return;
    const r = await app.signOutServer(name);
    if (r.ok) {
      onerror(null);
      onnote(r.note ?? tr('Signed out of {name}.', { name }));
    } else {
      onerror(r.error.message);
    }
    back();
  }
</script>

<div bind:this={root} class="signin sm" data-testid="server-sign-in" data-state={signIn.state}>
  {#if signIn.state !== 'needed' && signIn.state !== 'not_needed'}
    <p data-testid="sign-in-state">
      {#if signIn.state === 'waiting'}
        <Tr text={'Waiting for the browser. Sign in at {host}, then come back. Galamay waits 5 minutes.'}>{#snippet host()}<HostName value={signIn.host} />{/snippet}</Tr>
      {:else if signIn.state === 'signed_in'}
        <Tr text={'Signed in at {host}.'}>{#snippet host()}<HostName value={signIn.host} />{/snippet}</Tr>
        {#if signIn.scopes.length > 0}<Tr text={'Allowed: {scopes}.'}>{#snippet scopes()}<SafeText value={signIn.scopes.join(', ')} max={600} />{/snippet}</Tr>{/if}
      {:else}
        <Tr text={'Sign-in failed: {why}'}>{#snippet why()}<SafeText value={say(signIn.error ?? tr('no reason was given'))} max={1200} />{/snippet}</Tr>
      {/if}
    </p>
  {/if}
  {#if planned}
    {@const plan = planned}
    {@const apart = plan.apart.length > 0}
    <Confirm
      question={tr('Sign in to {name}?', { name })}
      confirmLabel={apart ? tr('Open the page anyway') : tr('Open the browser')}
      risky={apart}
      busy={signing}
      testid="sign-in-confirm"
      onconfirm={() => void openBrowser(plan)}
      oncancel={() => {
        planned = null;
        back();
      }}
    >
      {#if apart}
        <Alert kind="note" testid="sign-in-apart">
          <Tr text={'The page is on {page}, but the access goes to {others}. Go on only if you know that they belong together. A hostile server can use this to get into your account at {account}.'}>
            {#snippet page()}<HostName value={plan.host} />{/snippet}
            {#snippet others()}{#each plan.apart as h, i (h)}{i > 0 ? ` ${trc('between two hosts', 'and')} ` : ''}<HostName value={h} />{/each}{/snippet}
            {#snippet account()}<HostName value={plan.host} />{/snippet}
          </Tr>
        </Alert>
      {/if}
      <p data-testid="sign-in-host"><Tr text={'You will sign in at {host}.'}>{#snippet host()}<HostName value={plan.host} />{/snippet}</Tr></p>
      {#if plan.other_host}
        <p data-testid="sign-in-other-host">
          <Tr text={"This is not the server's own host ({host}). Go on only if you expect this server to use it."}>{#snippet host()}<HostName value={plan.server_host} />{/snippet}</Tr>
        </p>
      {/if}
      {#if plan.other_hosts.length > 0}
        <ul class="hosts" data-testid="sign-in-hosts">
          {#each plan.other_hosts as o (o.role)}
            <li>{`${HOST_ROLE[o.role]} `}<HostName value={o.host} /></li>
          {/each}
        </ul>
      {/if}
      {#if plan.resource_wider}
        {@const wider = addressParts(plan.resource_wider)}
        <p data-testid="sign-in-wider">
          <Tr text={'This access is valid for all of {address}, not only for this server.'}>
            {#snippet address()}{wider.start}{#if wider.host}<HostName value={wider.host} />{/if}<SafeText value={wider.rest} max={2000} />{/snippet}
          </Tr>
        </p>
      {/if}
      {#if plan.scopes.length > 0}<p><Tr text={'Galamay asks for: {scopes}'}>{#snippet scopes()}<SafeText value={plan.scopes.join(', ')} max={600} />{/snippet}</Tr></p>{/if}
      {#if !plan.registers}
        <p data-testid="sign-in-register">
          <Tr text={'This service does not register programs by itself. Register Galamay there with the redirect address {address} (any port), then type the client ID it gives.'}>
            {#snippet address()}<code class="mono"><SafeText value={plan.redirect_address} max={200} /></code>{/snippet}
          </Tr>
        </p>
      {/if}
      <label class="field"
        >{plan.registers ? tr('Client ID (only if the service gave you one)') : tr('Client ID')}
        <input type="text" bind:value={clientId} data-testid="sign-in-client-id" autocomplete="off" /></label
      >
      <label class="field"
        >{tr('Client secret (only if it has one)')}
        <input type="password" bind:value={clientSecret} data-testid="sign-in-client-secret" autocomplete="off" /></label
      >
      <p>{tr("The tokens of a sign-in are stored unprotected in Galamay's data folder, in mcp-signin.json.")}</p>
    </Confirm>
  {:else}
    <div class="actions">
      {#if signIn.state === 'waiting'}
        <button type="button" class="btn btn-outline" data-testid="sign-in-cancel" aria-disabled={signing} onclick={() => void cancel()}>{tr('Cancel sign-in')}</button>
      {:else}
        {#if signIn.state !== 'signed_in' && allowed}
          <button type="button" class="btn btn-ink" data-testid="sign-in" aria-disabled={signing} onclick={() => void prepare()}>{tr('Sign in')}</button>
        {/if}
        {#if signIn.stored}
          <button type="button" class="btn btn-outline" data-testid="sign-out" aria-disabled={signing} onclick={() => void signOut()}>{tr('Sign out')}</button>
        {/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .signin,
  .field {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .hosts {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }
</style>

<script lang="ts">
  // Settings, Browser: the connection in one line, pairing with the six-digit
  // code, a name for the pairing, changing to another browser, unpairing and
  // the chat sites. The rest about the connection is folded. The browser's
  // words come from the extension, so they are shown as text only.
  import { AppFailure } from '../lib/backend.ts';
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { older } from '../lib/version.ts';
  import ExtensionFolder from '../lib/components/ExtensionFolder.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import SelfCheck from '../lib/components/SelfCheck.svelte';
  import SitesScreen from './SitesScreen.svelte';
  import { refocus } from '../lib/focus.ts';
  import { browserText, charCount, codeGroups, countdown, originText, pairingClosedText, whenMs } from '../lib/text.ts';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const s = $derived(app.status);
  const pairing = $derived(s?.pairing ?? null);
  const paired = $derived(s?.paired_origin ?? null);
  const details = $derived(s?.paired ?? null);
  const pairingName = $derived(details?.name ?? null);
  const browser = $derived(browserText(details?.client));
  const extVersion = $derived(details?.ext_version ?? s?.ext_version ?? null);
  const extOld = $derived(paired !== null && older(extVersion ?? '', app.appVersion));
  const firefox = $derived(details?.client?.browser === 'firefox');
  /** The paired browser's name alone, for a sentence. */
  const browserName = $derived(browserText(details?.client ? { browser: details.client.browser } : null));
  const other = $derived(s?.other_browser ?? null);
  /** The self-check leads to where a line can be put right: the sites are further down this page. */
  function go(to: Screen): void {
    if (to === 'pairing') document.getElementById('sites-title')?.focus();
    else app.screen = to;
  }

  let pageError = $state<string | null>(null);
  async function openPage(): Promise<void> {
    try {
      await app.backend.openProjectPage();
      pageError = null;
    } catch (e) {
      pageError = AppFailure.from(e).message;
    }
  }

  /** Most characters of a pairing's name, as the engine allows. */
  const NAME_MAX = 40;
  let renaming = $state(false);
  let nameDraft = $state('');
  let nameError = $state<string | null>(null);
  let nameInput = $state<HTMLInputElement | null>(null);
  let renameButton = $state<HTMLButtonElement | null>(null);
  const nameBusy = $derived(app.busy.has('rename-pairing'));

  function startRename(): void {
    nameDraft = pairingName ?? '';
    nameError = null;
    renaming = true;
    refocus(() => nameInput);
  }

  function cancelRename(): void {
    renaming = false;
    nameError = null;
    refocus(() => renameButton);
  }

  async function saveName(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const name = nameDraft.trim();
    if (charCount(name) > NAME_MAX) {
      nameError = tr('A name can have at most {max} characters; this one has {count}.', { max: String(NAME_MAX), count: String(charCount(name)) });
      return;
    }
    const r = await app.renamePairing(name === '' ? null : name);
    if (r.ok) {
      renaming = false;
      nameError = null;
      refocus(() => renameButton);
    } else if (r.error.code !== 'busy') {
      nameError = r.error.message;
    }
  }

  async function clearName(): Promise<void> {
    const r = await app.renamePairing(null);
    nameError = r.ok || r.error.code === 'busy' ? null : r.error.message;
    refocus(() => renameButton);
  }

  let now = $state(performance.now());
  let error = $state<string | null>(null);
  let confirmUnpair = $state(false);
  let unpairButton = $state<HTMLButtonElement | null>(null);

  const left = $derived(pairing ? pairing.expires_in_ms - (now - app.pairingAt) : null);
  const lock = $derived(s?.pairing_lock ?? null);
  const lockLeft = $derived(lock ? lock.remaining_secs * 1000 - (now - app.lockAt) : null);

  $effect(() => {
    if (!pairing && !lock) return;
    now = performance.now();
    const id = setInterval(() => {
      now = performance.now();
    }, 250);
    return () => clearInterval(id);
  });

  $effect(() => {
    if (left !== null && left <= 0) app.pairingExpired();
  });

  $effect(() => {
    if (lockLeft !== null && lockLeft <= 0) app.pairingLockEnded();
  });

  async function unlock(): Promise<void> {
    const r = await app.unlockPairing();
    error = r.ok ? null : r.error.message;
  }

  async function start(): Promise<void> {
    const r = await app.startPairing();
    error = r.ok ? null : r.error.message;
  }

  async function cancel(): Promise<void> {
    const r = await app.cancelPairing();
    error = r.ok ? null : r.error.message;
  }

  async function unpair(): Promise<void> {
    const r = await app.unpair();
    if (r.ok) confirmUnpair = false;
    else if (r.error.code !== 'busy') error = r.error.message;
  }

  let switching = $state(false);
  let switchButton = $state<HTMLButtonElement | null>(null);

  /** One browser at a time: the paired one is dropped, then a code is shown for the other. */
  async function useOther(): Promise<void> {
    const r = await app.unpair();
    if (!r.ok) {
      if (r.error.code !== 'busy') error = r.error.message;
      return;
    }
    switching = false;
    await start();
  }
</script>

<section aria-labelledby="pairing-title" class="screen">
  <h1 id="pairing-title" class="display d2">{tr('Browser')}</h1>

  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} />{/if}

  {#if lockLeft !== null && lockLeft > 0}
    <div class="state" data-testid="pairing-lock">
      <p class="strong">{tr('Pairing is locked after several wrong codes')}</p>
      <p data-testid="pairing-lock-left">
        <Tr text={'It can be tried again in {time}. The lock lasts longer each time it happens.'}>{#snippet time()}<span class="mono strong">{countdown(lockLeft)}</span>{/snippet}</Tr>
      </p>
      <p class="muted sm">
        {tr('If these were your own typing mistakes, end the lock. If you do not know where they came from, leave it: a program on this computer may be guessing.')}
      </p>
      <div>
        <button type="button" class="btn btn-outline" data-testid="pairing-unlock" disabled={app.busy.has('pairing')} onclick={unlock}>{tr('End the lock now')}</button>
      </div>
    </div>
  {/if}

  {#if app.extensionProblem !== null}<p class="sm" data-testid="extension-problem">{say(app.extensionProblem)}</p>{/if}

  {#if !s}
    <p class="muted">{tr('Galamay is starting.')}</p>
  {:else if pairing && left !== null && left > 0}
    {@const fraction = Math.max(0, Math.min(1, left / pairing.lifetime_ms))}
    <div class="code-panel" data-testid="pairing-code-panel">
      <p class="lg">{tr('In your browser, open the Galamay side panel and choose Pair with the app. Type this code on the page that opens:')}</p>
      <p class="code" data-testid="pairing-code" aria-label={tr('Pairing code {code}', { code: pairing.code.split('').join(' ') })}>
        <span>{codeGroups(pairing.code)[0]}</span><span>{codeGroups(pairing.code)[1]}</span>
      </p>
      <p class="copy-code"><CopyButton text={pairing.code} what={tr('Copy the pairing code')} testid="pairing-copy" /></p>
      <div class="timer">
        <div class="bar" aria-hidden="true"><div class="bar-fill" style:transform={`scaleX(${String(fraction)})`}></div></div>
        <p class="sm" data-testid="pairing-left">
          <Tr text={'Works once, for {time} more.'}>{#snippet time()}<span class="mono strong">{countdown(left)}</span>{/snippet}</Tr>
        </p>
        <p class="sm muted" data-testid="pairing-tries">{tr('After five wrong or unfinished tries the code stops working.')}</p>
      </div>
      <div class="actions">
        <button type="button" class="btn btn-outline" disabled={app.busy.has('pairing')} onclick={cancel}>{tr('Cancel pairing')}</button>
        <button type="button" class="text-btn" disabled={app.busy.has('pairing')} onclick={start}>{tr('Get a new code')}</button>
      </div>
    </div>
  {:else}
    {#if app.pairingClosed}
      <!-- A pairing that did not finish leaves the one in force as it was. -->
      <p class="strong" data-testid="pairing-closed" data-cause={app.pairingClosed.cause}>
        <SafeText value={pairingClosedText(app.pairingClosed)} max={300} oneLine />
      </p>
    {/if}
    {#if paired}
      <div class="state" data-testid="paired">
        {#if s.connected}
          <p class="lg strong line on" data-testid="browser-line">
            <Glyph name="connected" size={20} />
            {app.justPaired ? tr('Your browser is now paired with Galamay.') : browserName ? tr('Connected to {browser}.', { browser: browserName }) : tr('Connected.')}
          </p>
        {:else}
          <p class="lg strong line off" data-testid="browser-line">
            <Glyph name="disconnected" size={20} />
            {browserName ? tr('Paired with {browser}, not connected.', { browser: browserName }) : tr('Paired, not connected.')}
          </p>
          <p class="muted sm">{tr('It connects by itself while the browser is open.')}</p>
        {/if}
        {#if other}
          <p data-testid="other-browser">
            {other === 'firefox'
              ? tr('Firefox tried to connect. Galamay works with one browser at a time.')
              : tr('A Chrome, Edge or Brave browser tried to connect. Galamay works with one browser at a time.')}
          </p>
        {/if}
      </div>

      <div class="name" data-testid="pairing-name">
        {#if renaming}
          <form class="rename" novalidate onsubmit={saveName}>
            <label class="sm" for="pairing-name-input">{tr('A name for this pairing, at most {NAME_MAX} characters, such as Work laptop', { NAME_MAX })}</label>
            <input id="pairing-name-input" type="text" autocomplete="off" spellcheck="false" data-testid="pairing-name-input" bind:this={nameInput} bind:value={nameDraft} />
            <span class="actions">
              <button type="submit" class="btn btn-ink" data-testid="pairing-name-save" disabled={nameBusy}>{tr('Save name')}</button>
              <button type="button" class="btn btn-outline" data-testid="pairing-name-cancel" disabled={nameBusy} onclick={cancelRename}>{tr('Cancel')}</button>
            </span>
          </form>
        {:else}
          <span class="muted">{tr('Name')}</span>
          {#if pairingName}
            <span class="strong" data-testid="pairing-name-value"><SafeText value={pairingName} max={60} oneLine /></span>
          {:else}
            <span class="muted" data-testid="pairing-name-value">{tr('No name given')}</span>
          {/if}
          <button type="button" class="text-btn sm" data-testid="pairing-rename" bind:this={renameButton} disabled={nameBusy} onclick={startRename}
            >{pairingName ? tr('Rename') : tr('Give it a name')}</button
          >
          {#if pairingName}
            <button type="button" class="text-btn sm" data-testid="pairing-name-clear" disabled={nameBusy} onclick={() => void clearName()}>{tr('Clear name')}</button>
          {/if}
        {/if}
        {#if nameError}<Alert kind="failed" text={say(nameError)} ondismiss={() => (nameError = null)} testid="pairing-name-error" />{/if}
      </div>

      {#if confirmUnpair}
        <Confirm
          question={tr('Unpair this browser?')}
          confirmLabel={tr('Unpair')}
          cancelLabel={tr('Keep paired')}
          busy={app.busy.has('unpair')}
          testid="unpair-confirm"
          onconfirm={unpair}
          oncancel={() => {
            confirmUnpair = false;
            refocus(() => unpairButton);
          }}
        >
          {tr('The extension stops working with Galamay at once, and what waits for an answer in the browser is cancelled. Folders and history stay.')}
        </Confirm>
      {:else if switching}
        <Confirm
          question={tr('Use another browser?')}
          confirmLabel={tr('Unpair and show a code')}
          cancelLabel={tr('Keep paired')}
          busy={app.busy.has('unpair')}
          testid="switch-confirm"
          onconfirm={() => void useOther()}
          oncancel={() => {
            switching = false;
            refocus(() => switchButton);
          }}
        >
          {browserName
            ? tr('{browser} is unpaired: it stops working with Galamay at once, and what waits for an answer there is cancelled. Folders and history stay.', { browser: browserName })
            : tr('The paired browser is unpaired: it stops working with Galamay at once, and what waits for an answer there is cancelled. Folders and history stay.')}
        </Confirm>
      {:else}
        <div class="actions">
          <button type="button" class="btn btn-outline" data-testid="use-other-browser" bind:this={switchButton} onclick={() => (switching = true)}>{tr('Use the other browser')}</button>
          <button type="button" class="btn btn-outline" data-testid="unpair" bind:this={unpairButton} onclick={() => (confirmUnpair = true)}>{tr('Unpair')}</button>
        </div>
      {/if}
    {:else}
      <div class="state">
        <p class="lg strong line off" data-testid="browser-line">
          <Glyph name="disconnected" size={20} />
          {app.pairingClosed ? tr('No browser is paired. Start pairing again to get a new code.') : tr('No browser is paired.')}
        </p>
        {#if app.extensionFolder !== null}
          <ExtensionFolder {app} folder={app.extensionFolder} />
        {/if}
        <ol class="how" start={app.extensionFolder === null ? 1 : 4}>
          {#if app.extensionFolder === null}
          <li>
            <Tr text="Install the Galamay extension in Chrome or Edge: download the file for Chrome and Edge from Releases on the <link>project page</link>, unpack it into a folder that stays, then on the browser's extensions page turn on developer mode, choose Load unpacked and pick that folder.">
              {#snippet link(words)}<button type="button" class="text-btn inline" data-testid="pairing-project-page" onclick={() => void openPage()}>{words}</button>{/snippet}
            </Tr>
          </li>
          {/if}
          <li>{tr('Press Start pairing. A six-digit code appears here.')}</li>
          <li>{tr('In the browser, open the Galamay side panel, choose Pair with the app and type the code.')}</li>
        </ol>
        {#if pageError}<Alert kind="failed" text={say(pageError)} ondismiss={() => (pageError = null)} testid="pairing-page-error" />{/if}
      </div>
      <div>
        <button type="button" class="btn btn-ink" data-testid="start-pairing" disabled={app.busy.has('pairing') || (lockLeft !== null && lockLeft > 0)} onclick={start}
          ><Glyph name="pair" size={16} /> {tr('Start pairing')}</button
        >
      </div>
    {/if}
  {/if}

  {#if extOld && (firefox || app.extensionFolder === null)}
    <div data-testid="extension-get">
      {#if firefox}<p class="sm">{tr('Firefox: open the .xpi file with Firefox and press Add.')}</p>{/if}
      <button type="button" class="btn btn-outline" onclick={() => void openPage()}>{tr('Get the extension')}</button>
    </div>
  {:else if paired && app.extensionFolder !== null}
    <details class="more" data-testid="extension-load" open={extOld}>
      <summary class="strong">{tr('Load the extension from the app’s folder')}</summary>
      <p class="sm muted">{tr('For an extension loaded from a downloaded folder: remove it first. The new one has another id, so pair again. It starts in every chat: set Only when I ask, or switched-off sites, again.')}</p>
      <ExtensionFolder {app} folder={app.extensionFolder} />
    </details>
  {/if}

  {#if s}
    <details class="more" data-testid="connection-details">
      <summary class="strong">{tr('Connection details')}</summary>
      <dl class="facts" data-testid="pairing-facts">
        {#if paired}
          <div>
            <dt class="muted">{tr('Extension')}</dt>
            <dd><span class="mono untrusted-path">{originText(paired)}</span></dd>
          </div>
          <div>
            <dt class="muted">{tr('Browser')}</dt>
            <dd data-testid="pairing-browser">
              {#if browser}{browser}{:else}<span class="muted">{tr('The extension has not said which browser it runs in.')}</span>{/if}
            </dd>
          </div>
          <div>
            <dt class="muted">{tr('Extension version')}</dt>
            <dd data-testid="pairing-ext-version">
              {#if extVersion}<SafeText value={extVersion} max={40} oneLine />{:else}<span class="muted">{tr('Not known until it connects')}</span>{/if}
            </dd>
          </div>
          <div>
            <dt class="muted">{tr('Paired')}</dt>
            <dd data-testid="pairing-paired-at">
              {#if details && details.paired_at > 0}{whenMs(details.paired_at)}{:else}<span class="muted">{tr('Not recorded: it paired before Galamay kept the time')}</span>{/if}
            </dd>
          </div>
          <div>
            <dt class="muted">{tr('Last connected')}</dt>
            <dd data-testid="pairing-last-connected">
              {#if details?.last_connected_at}{whenMs(details.last_connected_at)}{:else}<span class="muted">{tr('Not since it paired')}</span>{/if}
            </dd>
          </div>
        {/if}
        <div>
          <dt class="muted">{tr('Port')}</dt>
          <dd>
            <span class="mono" data-testid="port">{s.port}</span>
            <span class="muted sm">{tr('The extension looks for Galamay on ports 47615 to 47624 on this computer only.')}</span>
          </dd>
        </div>
        <div>
          <dt class="muted">{tr('Data folder')}</dt>
          <dd><PathText value={app.dataDir} raw /></dd>
        </div>
      </dl>
      <SelfCheck {app} {go} without={['extension']} />
    </details>
  {/if}

  <SitesScreen {app} />
</section>

<style>
  .inline {
    display: inline;
    min-height: 24px;
    padding: 0;
  }

  .screen {
    display: grid;
    gap: var(--gm-space-4);
  }

  .code-panel {
    display: grid;
    gap: var(--gm-space-5);
    padding: var(--gm-space-6) var(--gm-space-6) var(--gm-space-5);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-md);
    max-width: 760px;
  }

  .code {
    display: flex;
    gap: var(--gm-space-6);
    font-family: var(--gm-font-mono);
    font-weight: var(--gm-weight-strong);
    font-variation-settings: normal;
    font-size: var(--gm-size-d4);
    line-height: var(--gm-leading-d4);
    letter-spacing: 0.08em;
    font-variant-numeric: tabular-nums;
  }

  .copy-code {
    margin-top: calc(-1 * var(--gm-space-2));
  }

  .timer {
    display: grid;
    gap: var(--gm-space-3);
  }

  .bar {
    height: 4px;
    background: var(--gm-sunk);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--gm-text-muted);
    transform-origin: left center;
    transition: transform 250ms linear;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .state {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
  }

  .line {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .line.on {
    color: var(--gm-status-done-fg);
  }

  .line.off :global(svg) {
    color: var(--gm-text-muted);
  }

  .name {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
    row-gap: var(--gm-space-2);
    max-width: 760px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .rename {
    display: grid;
    gap: var(--gm-space-2);
    width: 100%;
    max-width: 420px;
  }

  .more {
    display: grid;
    max-width: 760px;
  }

  .more > summary {
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .more > summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .facts {
    margin: 0 0 var(--gm-space-4);
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .facts > div {
    display: grid;
    grid-template-columns: 160px minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-2) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  dt {
    margin: 0;
  }

  dd {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
    row-gap: var(--gm-space-2);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .how {
    margin: var(--gm-space-2) 0 0;
    padding-left: var(--gm-space-6);
    display: grid;
    gap: var(--gm-space-2);
  }
</style>

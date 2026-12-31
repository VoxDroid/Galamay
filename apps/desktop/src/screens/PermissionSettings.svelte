<script lang="ts">
  // Settings, Permissions: every rule that holds in all chats. The approval
  // mode (kept by the engine), what always asks, what new chats may do,
  // secrets, the web and the command rules.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ApprovalMode } from '../lib/types.ts';
  import { ALWAYS_ASKS, EVERY_MODE, MODES, raiseAsks } from '../lib/modes.ts';
  import ModeConfirm from './ModeConfirm.svelte';
  import Fold from './Fold.svelte';
  import { ACCESS_WORDS, accessLabel } from '../lib/access.ts';
  import AccessSettings from './AccessSettings.svelte';
  import CommandRules from './CommandRules.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import { refocus } from '../lib/focus.ts';
  import { RULE_WORDS, SAFETY_WORDS, WEB_WORDS } from '../lib/text.ts';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let modeError = $state<string | null>(null);
  /** A raise waiting for its confirmation. */
  let raising = $state<ApprovalMode | null>(null);
  const modeBusy = $derived(app.busy.has('mode'));
  const modeRadios: Record<string, HTMLInputElement | undefined> = {};

  async function pickMode(e: Event, to: ApprovalMode): Promise<void> {
    const from = app.mode;
    if (from === null) return;
    modeError = null;
    // The radio shows the mode in force until the new one is, or is confirmed.
    (e.currentTarget as HTMLInputElement).checked = false;
    showMode(from);
    if (await raiseAsks(app, from, to)) {
      raising = to;
      return;
    }
    const r = await app.setMode(to);
    if (!r.ok) modeError = r.error.message;
    showMode(app.mode);
  }

  /** An arrow key moves to the next choice and takes it only with Space: one key press must not let everything go ahead. */
  function moveMode(e: KeyboardEvent, at: number): void {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
    if (step === undefined) return;
    e.preventDefault();
    modeRadios[(MODES[(at + step + MODES.length) % MODES.length] as (typeof MODES)[number]).value]?.focus();
  }

  /** The radios show this mode. They are gone when the answer came after the page was left. */
  function showMode(mode: ApprovalMode | null): void {
    for (const m of MODES) {
      const radio = modeRadios[m.value];
      if (radio) radio.checked = m.value === mode;
    }
  }

  function closeRaise(raised: boolean): void {
    const to = raising;
    raising = null;
    const back = modeRadios[raised && to ? to : (app.mode ?? 'manual')];
    if (back) {
      if (raised) back.checked = true;
      back.focus();
    }
  }

  // A box shows what was saved: when saving fails it goes back.
  async function toggle(
    e: Event,
    set: (on: boolean) => ReturnType<AppState['setStartInTray']>,
    saved: () => boolean,
    failed: (message: string | null) => void,
  ): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    failed(null);
    const r = await set(box.checked);
    box.checked = saved();
    if (!r.ok) failed(r.error.message);
  }

  // Whether values that look like secrets are masked. Turning it off asks first.
  let safetyError = $state<string | null>(null);
  let maskAsk = $state(false);
  let maskBox = $state<HTMLInputElement | null>(null);

  function changeMask(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    if (box.checked) {
      void toggle(e, (on) => app.setSafetySettings({ mask_secrets: on }), () => app.safetySettings?.mask_secrets ?? true, (m) => (safetyError = m));
      return;
    }
    // The box shows what is in force until the question is answered.
    box.checked = true;
    safetyError = null;
    maskAsk = true;
  }

  async function turnMaskingOff(): Promise<void> {
    const r = await app.setSafetySettings({ mask_secrets: false });
    maskAsk = false;
    safetyError = r.ok ? null : r.error.message;
    refocus(() => maskBox);
  }

  // Web access: whether the web tools exist, local addresses, the hosts Auto mode may call without asking, and where searches go.
  const web = $derived(app.webSettings);
  let webError = $state<string | null>(null);
  let localAsk = $state(false);
  let localBox = $state<HTMLInputElement | null>(null);
  let readText = $state<string | null>(null);
  let writeText = $state<string | null>(null);
  const hostLines = (s: string): string[] => s.split(/\r?\n/u).map((l) => l.trim()).filter((l) => l !== '');

  function changeLocal(e: Event): void {
    const box = e.currentTarget as HTMLInputElement;
    if (!box.checked) {
      void toggle(e, (on) => app.setWebSettings({ allow_local: on }), () => app.webSettings?.allow_local ?? false, (m) => (webError = m));
      return;
    }
    // The box shows what is in force until the question is answered.
    box.checked = false;
    webError = null;
    localAsk = true;
  }

  async function allowLocal(): Promise<void> {
    const r = await app.setWebSettings({ allow_local: true });
    localAsk = false;
    webError = r.ok ? null : r.error.message;
    refocus(() => localBox);
  }

  async function saveHosts(): Promise<void> {
    if (!web) return;
    const r = await app.setWebSettings({
      read_hosts: hostLines(readText ?? web.read_hosts.join('\n')),
      write_hosts: hostLines(writeText ?? web.write_hosts.join('\n')),
    });
    webError = r.ok ? null : r.error.message;
    if (r.ok) {
      readText = null;
      writeText = null;
    }
  }

  // What is not as it was shipped, said on the closed groups.
  const safetyNotes = $derived([app.safetySettings?.mask_secrets === false && tr('Secrets are not masked'), app.safetySettings?.pause_on_model_change === true && SAFETY_WORDS.modelLabel]);
  const webNotes = $derived([
    web?.enabled === false && tr('Off'),
    web?.allow_local === true && tr('This computer and your network allowed'),
    web !== null && web.read_hosts.length + web.write_hosts.length > 0 && tr('Hosts listed'),
    web?.search_source === 'searxng' && WEB_WORDS.searxLabel,
  ]);

  // Where searches go. SearXNG is in force only once an address is saved, so
  // picking it with no address shows the field first.
  let searxPicked = $state(false);
  let searxText = $state<string | null>(null);
  let duckBox = $state<HTMLInputElement | null>(null);
  let searxBox = $state<HTMLInputElement | null>(null);
  const searchSource = $derived(searxPicked ? 'searxng' : (web?.search_source ?? 'duckduckgo'));
  const searxAddress = $derived(searxText ?? web?.searxng_url ?? '');

  /** The buttons show what was chosen, also after a save that failed. */
  function syncSearch(): void {
    if (duckBox) duckBox.checked = searchSource === 'duckduckgo';
    if (searxBox) searxBox.checked = searchSource === 'searxng';
  }

  async function searchWithDefault(): Promise<void> {
    webError = null;
    searxPicked = false;
    searxText = null;
    if (web && web.search_source !== 'duckduckgo') {
      const r = await app.setWebSettings({ search_source: 'duckduckgo' });
      webError = r.ok ? null : r.error.message;
    }
    syncSearch();
  }

  function pickSearx(): void {
    webError = null;
    if (searxAddress.trim() === '') searxPicked = true;
    else void saveSearx();
  }

  async function saveSearx(): Promise<void> {
    if (searxAddress.trim() === '') return;
    const r = await app.setWebSettings({ search_source: 'searxng', searxng_url: searxAddress.trim() });
    webError = r.ok ? null : r.error.message;
    searxPicked = !r.ok;
    if (r.ok) searxText = null;
    syncSearch();
  }
</script>

<fieldset class="choices" disabled={modeBusy || app.mode === null} data-testid="mode-choices">
  <legend class="display d1">{tr('Approval mode')}</legend>
  {#each MODES as m, i (m.value)}
    <label class="choice">
      <input
        type="radio"
        name="approval-mode"
        value={m.value}
        checked={app.mode === m.value}
        data-testid={`mode-${m.value}`}
        bind:this={modeRadios[m.value]}
        onchange={(e) => void pickMode(e, m.value)}
        onkeydown={(e) => moveMode(e, i)}
      />
      <span><span class="strong">{m.label}</span> <span class="muted">{m.short}</span></span>
    </label>
  {/each}
  <Fold title={tr('The exact rules')} testid="mode-rules">
    <dl class="facts">
      {#each MODES as m (m.value)}
        <div><dt>{m.label}</dt><dd>{m.does}</dd></div>
      {/each}
    </dl>
  </Fold>
  {#if app.mode === null}<p class="muted sm">{tr("The mode can be changed while Galamay's engine runs.")}</p>{/if}
  {#if app.modeNote}<p class="sm muted" role="status" data-testid="settings-mode-note">{app.modeNote}</p>{/if}
</fieldset>
{#if modeError}<Alert kind="failed" text={say(modeError)} ondismiss={() => (modeError = null)} testid="mode-error" />{/if}
{#if raising}<ModeConfirm {app} to={raising} onclose={closeRaise} />{/if}

<section class="always" aria-labelledby="always-title" data-testid="always-asks">
  <h2 id="always-title" class="strong">{tr('Always asks, in every mode')}</h2>
  <ul>
    {#each ALWAYS_ASKS as line (line)}<li>{line}</li>{/each}
  </ul>
  <p class="muted sm">{EVERY_MODE}</p>
</section>

<div class="folds">
<Fold title={ACCESS_WORDS.legend} notes={[app.defaultAccess !== 'full' && accessLabel(app.defaultAccess)]} testid="fold-new-chats">
<AccessSettings {app} />
</Fold>

<Fold title={tr('Safety')} notes={safetyNotes} testid="fold-safety">
<fieldset class="boxes" disabled={app.busy.has('safety') || !app.safetySettings || maskAsk} data-testid="safety-settings">
  <legend class="visually-hidden">{tr('Safety')}</legend>
  <label class="box">
    <input type="checkbox" data-testid="mask-secrets" bind:this={maskBox} checked={app.safetySettings?.mask_secrets ?? true} onchange={changeMask} />
    <span>
      <span class="strong">{SAFETY_WORDS.label}</span>
      <span class="muted sm" data-testid="mask-secrets-help">{SAFETY_WORDS.help}</span>
    </span>
  </label>
  <label class="box">
    <input
      type="checkbox"
      data-testid="pause-on-model-change"
      checked={app.safetySettings?.pause_on_model_change ?? false}
      onchange={(e) =>
        void toggle(e, (on) => app.setSafetySettings({ pause_on_model_change: on }), () => app.safetySettings?.pause_on_model_change ?? false, (m) => (safetyError = m))}
    />
    <span>
      <span class="strong">{SAFETY_WORDS.modelLabel}</span>
      <span class="muted sm" data-testid="pause-on-model-change-help">{SAFETY_WORDS.modelHelp}</span>
    </span>
  </label>
</fieldset>
{#if maskAsk}
  <Confirm
    question={SAFETY_WORDS.offQuestion}
    confirmLabel={SAFETY_WORDS.offConfirm}
    busy={app.busy.has('safety')}
    testid="mask-off-confirm"
    onconfirm={() => void turnMaskingOff()}
    oncancel={() => {
      maskAsk = false;
      refocus(() => maskBox);
    }}
  >
    {SAFETY_WORDS.offDetail}
  </Confirm>
{/if}
{#if safetyError}<Alert kind="failed" text={say(safetyError)} ondismiss={() => (safetyError = null)} testid="safety-error" />{/if}
</Fold>

<Fold title={WEB_WORDS.legend} notes={webNotes} testid="fold-web">
<fieldset class="boxes" disabled={app.busy.has('web') || !web || localAsk} data-testid="web-settings">
  <legend class="visually-hidden">{WEB_WORDS.legend}</legend>
  <label class="box">
    <input
      type="checkbox"
      data-testid="web-enabled"
      checked={web?.enabled ?? true}
      onchange={(e) => void toggle(e, (on) => app.setWebSettings({ enabled: on }), () => app.webSettings?.enabled ?? true, (m) => (webError = m))}
    />
    <span>
      <span class="strong">{WEB_WORDS.label}</span>
      <span class="muted sm" data-testid="web-enabled-help">{WEB_WORDS.help}</span>
    </span>
  </label>
  <label class="box">
    <input type="checkbox" data-testid="web-allow-local" bind:this={localBox} checked={web?.allow_local ?? false} onchange={changeLocal} />
    <span>
      <span class="strong">{WEB_WORDS.localLabel}</span>
      <span class="muted sm">{WEB_WORDS.localHelp}</span>
    </span>
  </label>
  <div class="hosts">
    <label>
      <span class="strong sm">{WEB_WORDS.readLabel}</span>
      <textarea rows="3" data-testid="web-read-hosts" value={readText ?? web?.read_hosts.join('\n') ?? ''} oninput={(e) => (readText = e.currentTarget.value)}></textarea>
    </label>
    <label>
      <span class="strong sm">{WEB_WORDS.writeLabel}</span>
      <textarea rows="3" data-testid="web-write-hosts" value={writeText ?? web?.write_hosts.join('\n') ?? ''} oninput={(e) => (writeText = e.currentTarget.value)}></textarea>
    </label>
  </div>
  <p class="sm muted">{WEB_WORDS.hostHelp}</p>
  <div>
    <button type="button" class="btn btn-outline" data-testid="web-hosts-save" disabled={readText === null && writeText === null} onclick={() => void saveHosts()}>{tr('Save hosts')}</button>
  </div>
  <details class="search" data-testid="web-search">
    <summary>
      <span class="strong">{WEB_WORDS.searchLegend}</span>
      {#if web?.search_source === 'searxng'}<span class="muted sm">{WEB_WORDS.searxLabel}</span>{/if}
    </summary>
    <label class="box">
      <input type="radio" name="web-search-source" data-testid="web-search-duckduckgo" bind:this={duckBox} checked={searchSource === 'duckduckgo'} onchange={() => void searchWithDefault()} />
      <span>
        <span class="strong">{WEB_WORDS.duckLabel}</span>
        <span class="muted sm">{WEB_WORDS.duckHelp}</span>
      </span>
    </label>
    <label class="box">
      <input type="radio" name="web-search-source" data-testid="web-search-searxng" bind:this={searxBox} checked={searchSource === 'searxng'} onchange={pickSearx} />
      <span>
        <span class="strong">{WEB_WORDS.searxLabel}</span>
        <span class="muted sm">{WEB_WORDS.searxHelp}</span>
      </span>
    </label>
    {#if searchSource === 'searxng'}
      <label class="address">
        <span class="strong sm">{WEB_WORDS.searxUrlLabel}</span>
        <!-- i18n: same -->
        <input
          type="url"
          autocomplete="off"
          spellcheck="false"
          placeholder="https://search.example.org"
          data-testid="web-search-url"
          value={searxAddress}
          oninput={(e) => (searxText = e.currentTarget.value)}
          onkeydown={(e) => {
            if (e.key === 'Enter') void saveSearx();
          }}
        />
      </label>
      {#if searxPicked && web?.search_source !== 'searxng'}<p class="sm muted" data-testid="web-search-unsaved">{WEB_WORDS.searxUnsaved}</p>{/if}
      <div>
        <button type="button" class="btn btn-outline" data-testid="web-search-save" disabled={searxAddress.trim() === '' || (searxText === null && !searxPicked)} onclick={() => void saveSearx()}>{WEB_WORDS.searxSave}</button>
      </div>
    {/if}
  </details>
</fieldset>
{#if localAsk}
  <Confirm
    question={WEB_WORDS.localQuestion}
    confirmLabel={WEB_WORDS.localConfirm}
    busy={app.busy.has('web')}
    testid="web-local-confirm"
    onconfirm={() => void allowLocal()}
    oncancel={() => {
      localAsk = false;
      refocus(() => localBox);
    }}
  >
    {WEB_WORDS.localDetail}
  </Confirm>
{/if}
{#if webError}<Alert kind="failed" text={say(webError)} ondismiss={() => (webError = null)} testid="web-error" />{/if}
</Fold>

<Fold title={RULE_WORDS.heading} notes={[app.commandRules.length > 0 && trn(app.commandRules.length, '{n} rule', '{n} rules')]} testid="fold-rules">
<CommandRules {app} />
</Fold>
</div>

<style>
  .folds {
    max-width: 760px;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .search > summary {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: var(--gm-space-4);
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .always {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
    padding: var(--gm-space-3) var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
  }

  .always h2 {
    margin: 0;
    font-size: var(--gm-size-md);
  }

  .always ul {
    margin: 0;
    padding-left: 1.2em;
  }

  .hosts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: var(--gm-space-4);
  }

  .hosts label,
  .address {
    display: grid;
    align-content: start;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .search > :global(* + *) {
    margin-top: var(--gm-space-3);
  }
</style>

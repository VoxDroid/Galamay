<script lang="ts">
  // The pairing page, which opens by itself after a new install: type the code
  // the app shows and it is sent at the sixth digit. Once paired it says where
  // Galamay works, with a way to change it, and opens a new chat.
  import { onMount } from 'svelte';
  import type { PairResult } from '../../background/link.ts';
  import type { BgToPanel, Mode, Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { linkNeedsPairing, pairFailureText } from '../lib/text.ts';
  import { KEPT_AFTER_CUT } from '../../shared/pairing-words.ts';
  import { proseParts } from '../lib/visible.ts';
  import { onLanguageReload } from '../../shared/language.ts';
  import Glyph from '../components/Glyph.svelte';
  import LinkStatusLine from '../components/LinkStatusLine.svelte';
  import Mark from '../components/Mark.svelte';
  import Pieces from '../components/Pieces.svelte';
  import InfoView from '../components/InfoView.svelte';
  import { tr, trc, trKey } from '../../generated/i18n/tr.ts';

  /** About or Help, shown in place of the pairing form until Back. */
  let info = $state<'about' | 'help' | null>(null);

  let snapshot = $state<Snapshot | null>(null);
  let code = $state('');
  let busy = $state(false);
  let result = $state<PairResult | null>(null);
  let bg: BackgroundLink | null = null;
  let req = 0;
  /** Told when the pairing that runs has its answer. */
  let settled: (() => void)[] = [];

  // The app names its language right after pairing, and the page loads again in it: the answer has to come through that.
  const PAIRED_KEY = 'paired';
  if (sessionStorage.getItem(PAIRED_KEY) !== null) {
    sessionStorage.removeItem(PAIRED_KEY);
    result = { ok: true };
  }
  onLanguageReload(async () => {
    if (busy) await new Promise<void>((done) => settled.push(done));
    if (result?.ok === true) sessionStorage.setItem(PAIRED_KEY, '1');
  });
  function answered(): void {
    busy = false;
    for (const done of settled.splice(0)) done();
  }

  const isPaired = (s: Snapshot | null): boolean => s !== null && s.link.kind !== 'not_paired' && s.link.kind !== 'old_pairing';

  const valid = $derived(/^\d{6}$/.test(code));
  const keptAfterCut = $derived(!busy && snapshot?.link.kind === 'connected' && snapshot.link.keptAfterCut === true);
  /** The user wants to pair although this browser is paired: with an app that was installed again, say. */
  let again = $state(false);
  /** Paired, whether the app answers now or not, and no other app is there instead: the code has nothing left to do. */
  const done = $derived.by(() => {
    if (result?.ok === true || keptAfterCut) return true;
    if (again) return false;
    const link = snapshot?.link;
    if (link === undefined || linkNeedsPairing(link)) return false;
    return link.kind === 'connected' || ((link.kind === 'app_not_found' || link.kind === 'disconnected') && link.unconfirmed !== true && link.found !== 'other_app');
  });
  /** Up to six sites a new chat can be opened on. */
  const newChats = (providers: Snapshot['providers']) => providers.flatMap((p) => (p.url === undefined ? [] : [{ id: p.id, name: p.name, url: p.url }])).slice(0, 6);
  /** The choice of where Galamay works is shown. */
  let changing = $state(false);
  const MODE_WORDS: ReadonlyArray<{ mode: Mode; words: string }> = [
    { mode: 'every', words: tr('Every chat') },
    { mode: 'ask', words: tr('Only when I ask') },
    { mode: 'off', words: tr('Off') },
  ];
  const WORKS: Record<Mode, string> = {
    every: tr('Galamay works in every new message on these sites.'),
    ask: tr('Galamay works only in the chats you choose in the side panel.'),
    off: tr('Galamay is off.'),
  };
  let field = $state<HTMLInputElement | null>(null);
  // The code box has the focus when the page opens, and again after a try that
  // did not pair, then with the code selected: typing another one replaces it.
  $effect(() => {
    if (busy) return;
    field?.focus();
    if (result?.ok === false) field?.select();
  });

  onMount(() => {
    bg = connectBackground(
      (m: BgToPanel) => {
        if (m.k === 'snapshot') {
          // Forgotten here or by the app: "paired" is no longer true.
          if (result?.ok === true && isPaired(snapshot) && !isPaired(m.snapshot)) result = null;
          snapshot = m.snapshot;
        }
        else if (m.k === 'pair_result' && m.req === req) {
          result = m.result;
          if (m.result.ok) code = '';
          answered();
        }
      },
      () => {
        // The worker stopped while pairing: no answer will come for this try.
        if (!busy) return;
        req += 1;
        result = { ok: false, reason: 'interrupted', message: '' };
        answered();
      },
    );
    return () => bg?.close();
  });

  function onInput(e: Event): void {
    const el = e.currentTarget as HTMLInputElement;
    const before = code;
    code = el.value.replace(/\D/g, '').slice(0, 6);
    el.value = code;
    // Six digits that are new send themselves; the button is for the keyboard and for the same code again.
    if (code !== before && code.length === 6) send();
  }

  function send(): void {
    if (!/^\d{6}$/.test(code) || busy) return;
    busy = true;
    result = null;
    req += 1;
    bg?.post({ k: 'pair', code, req });
  }

  function submit(e: SubmitEvent): void {
    e.preventDefault();
    send();
  }
</script>

<main class="page" data-testid="pairing">
  <header class="top">
    <Mark size={32} />
    <span class="display d1">Galamay</span>
    <div class="links">
      <button type="button" class="text-btn sm" data-testid="open-help" onclick={() => (info = 'help')}>{tr('Help')}</button>
      <button type="button" class="text-btn sm" data-testid="open-about" onclick={() => (info = 'about')}>{tr('About')}</button>
    </div>
  </header>

  {#if info !== null}
    <InfoView view={info} onback={() => (info = null)} />
  {:else}
  <h1 class="display d2">{tr('Pair with the Galamay app')}</h1>

  {#if snapshot}
    <LinkStatusLine status={snapshot.link} onRetry={() => bg?.post({ k: 'reconnect' })} />
  {/if}

  <section class="step">
    {#if !done}
      <p>{tr('Galamay shows a code. Type it here.')}</p>

      <form onsubmit={submit} class="form">
        <label for="code" class="sm strong">{tr('Code from the app')}</label>
        <div class="row">
          <input
            bind:this={field}
            id="code"
            type="text"
            class="code"
            data-testid="pair-code"
            inputmode="numeric"
            autocomplete="one-time-code"
            maxlength="6"
            placeholder="000000"
            value={code}
            oninput={onInput}
            disabled={busy}
          />
          <button class="btn btn-ink" type="submit" data-testid="pair-submit" disabled={!valid || busy}
            ><Glyph name="pair" size={16} />{` ${busy ? trc('while pairing runs', 'Pairing') : tr('Pair')}`}</button
          >
        </div>
      </form>
    {/if}

    {#if keptAfterCut}
      <!-- Section 2, "Pending pairing": the app kept the pairing whose last step was cut off. -->
      <p class="result ok" role="status" data-testid="pair-result" data-ok="true" data-kept="true">
        <Glyph name="done" size={16} /><span>{trKey(KEPT_AFTER_CUT)}</span>
      </p>
    {:else if result}
      {#if result.ok}
        <p class="result ok" role="status" data-testid="pair-result" data-ok="true">
          <Glyph name="done" size={16} /><span>{tr('Paired. Galamay is connected to the app.')}</span>
        </p>
      {:else}
        <p class="result failed" role="alert" data-testid="pair-result" data-ok="false" data-reason={result.reason} data-cause={result.cause}>
          <Glyph name="failed" size={16} /><span class="untrusted"
            ><span class="strong">{tr('Pairing failed:')}</span> <Pieces pieces={proseParts(pairFailureText(result.reason, result.message, result.cause))} /></span
          >
        </p>
      {/if}
    {/if}

    {#if done && snapshot}
      {@const sites = newChats(snapshot.providers)}
      <div class="works" data-testid="works">
        <p>
          {`${WORKS[snapshot.settings.mode]} `}
          <button type="button" class="text-btn" data-testid="change-works" aria-expanded={changing} onclick={() => (changing = !changing)}>{tr('Change')}</button>
        </p>
        {#if changing}
          <fieldset class="options">
            <legend class="visually-hidden">{tr('Galamay works in')}</legend>
            {#each MODE_WORDS as m (m.mode)}
              <label class="option sm">
                <input type="radio" name="galamay-mode" value={m.mode} checked={snapshot.settings.mode === m.mode} data-testid={`mode-${m.mode}`} onchange={() => bg?.post({ k: 'mode', mode: m.mode })} />
                <span>{m.words}</span>
              </label>
            {/each}
          </fieldset>
        {/if}
        {#if sites.length > 0 && snapshot.settings.mode !== 'off'}
          <div class="sites">
            {#each sites as site (site.id)}
              <button type="button" class="btn btn-outline" data-testid="open-site" data-site={site.id} onclick={() => void chrome.tabs.create({ url: site.url })}>{site.name}</button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
  </section>

  {#if isPaired(snapshot)}
    <p class="forget">
      {#if done && result?.ok !== true}<button type="button" class="text-btn sm" data-testid="pair-another" onclick={() => (again = true)}>{tr('Type another code')}</button>{/if}
      <button type="button" class="text-btn sm" data-testid="unpair" onclick={() => bg?.post({ k: 'unpair' })}>{tr('Forget this pairing')}</button>
    </p>
  {/if}

  {#if snapshot && snapshot.providers.length === 0}
    <p class="sm muted" data-testid="no-providers">{tr('This build of Galamay supports no chat site.')}</p>
  {/if}
  {/if}
</main>

<style>
  .page {
    display: grid;
    gap: var(--gm-space-5);
    max-width: 640px;
    padding: var(--gm-space-7) var(--gm-space-6);
  }

  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--gm-space-3);
  }

  .links {
    display: flex;
    gap: var(--gm-space-3);
    margin-left: auto;
    white-space: nowrap;
  }

  .step {
    display: grid;
    gap: var(--gm-space-5);
    padding: var(--gm-space-6);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-md);
  }

  .form {
    display: grid;
    gap: var(--gm-space-3);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .code {
    width: 9ch;
    font-size: var(--gm-size-d1);
    line-height: var(--gm-leading-d1);
    letter-spacing: 0.12em;
    padding: var(--gm-space-3) var(--gm-space-4);
    box-sizing: content-box;
  }

  .result {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-left: 3px solid var(--gm-text);
    border-radius: 0 var(--gm-radius-sm) var(--gm-radius-sm) 0;
  }

  .result > :global(svg) {
    margin-top: 2px;
  }

  .result.ok {
    border-left-color: var(--gm-status-done-mark);
  }

  .result.ok > :global(svg) {
    color: var(--gm-status-done-fg);
  }

  .works {
    display: grid;
    gap: var(--gm-space-4);
  }

  .options {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-4);
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }

  .option {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    min-height: var(--gm-hit-min);
    cursor: pointer;
  }

  .sites {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2);
  }
</style>

<script lang="ts">
  import { onMount } from 'svelte';
  import type { PairResult } from '../../background/link.ts';
  import type { BgToPanel, Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { pairFailureText } from '../lib/text.ts';
  import { KEPT_AFTER_CUT } from '../../shared/pairing-words.ts';
  import { proseParts } from '../lib/visible.ts';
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

  const valid = $derived(/^\d{6}$/.test(code));
  const keptAfterCut = $derived(!busy && snapshot?.link.kind === 'connected' && snapshot.link.keptAfterCut === true);

  onMount(() => {
    bg = connectBackground(
      (m: BgToPanel) => {
        if (m.k === 'snapshot') snapshot = m.snapshot;
        else if (m.k === 'pair_result' && m.req === req) {
          busy = false;
          result = m.result;
          if (m.result.ok) code = '';
        }
      },
      () => {
        // The worker stopped while pairing: no answer will come for this try.
        if (!busy) return;
        busy = false;
        req += 1;
        result = { ok: false, reason: 'interrupted', message: '' };
      },
    );
    return () => bg?.close();
  });

  function onInput(e: Event): void {
    const el = e.currentTarget as HTMLInputElement;
    code = el.value.replace(/\D/g, '').slice(0, 6);
    el.value = code;
  }

  function submit(e: SubmitEvent): void {
    e.preventDefault();
    if (!valid || busy) return;
    busy = true;
    result = null;
    req += 1;
    bg?.post({ k: 'pair', code, req });
  }
</script>

<main class="page" data-testid="pairing">
  <header class="top">
    <Mark size={32} />
    <span class="display d1">Galamay</span>
    <span class="spacer"></span>
    <button type="button" class="text-btn sm" data-testid="open-help" onclick={() => (info = 'help')}>{tr('Help')}</button>
    <button type="button" class="text-btn sm" data-testid="open-about" onclick={() => (info = 'about')}>{tr('About')}</button>
  </header>

  {#if info !== null}
    <InfoView view={info} onback={() => (info = null)} />
  {:else}
  <h1 class="display d2">{tr('Pair with the Galamay app')}</h1>

  {#if snapshot}
    <LinkStatusLine status={snapshot.link} onRetry={() => bg?.post({ k: 'reconnect' })} />
  {/if}

  <section class="step">
    <p>{tr('In the Galamay app on this computer, open Settings, then Pairing, and start it. The app shows a six-digit code. Type it here.')}</p>

    <form onsubmit={submit} class="form">
      <label for="code" class="sm strong">{tr('Code from the app')}</label>
      <div class="row">
        <input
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
          ><Glyph name="pair" size={16} /> {busy ? trc('while pairing runs', 'Pairing') : tr('Pair')}</button
        >
      </div>
      <p class="sm muted">{tr('The code works once, for two minutes.')}</p>
    </form>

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
  </section>

  {#if snapshot && snapshot.link.kind !== 'not_paired' && snapshot.link.kind !== 'old_pairing'}
    <section class="forget">
      <hr class="hair" />
      <p class="sm muted">{tr('Forgetting the pairing disconnects this browser from the app. You can pair again later.')}</p>
      <p>
        <button type="button" class="btn btn-outline" data-testid="unpair" onclick={() => bg?.post({ k: 'unpair' })}>{tr('Forget this pairing')}</button>
      </p>
    </section>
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
    align-items: center;
    gap: var(--gm-space-3);
  }

  .spacer {
    flex: 1;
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

  .forget {
    display: grid;
    gap: var(--gm-space-3);
  }
</style>

<script lang="ts">
  // The six-digit code of the setup. It is there as soon as it can be used and
  // a new one takes its place when its two minutes are over, so nobody has to
  // hurry. It is not renewed after wrong tries or a lock: somebody else may be
  // guessing, and then a person decides.
  import type { AppState } from '../state.svelte.ts';
  import { codeGroups, countdown, pairingClosedText } from '../text.ts';
  import Alert from './Alert.svelte';
  import CopyButton from './CopyButton.svelte';
  import type { PairingView } from '../types.ts';
  import SafeText from './SafeText.svelte';
  import Tr from '../../generated/i18n/Tr.svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  /** Codes shown one after another without anyone asking: half an hour of them. */
  const MOST = 15;

  let { app }: { app: AppState } = $props();

  let now = $state(performance.now());
  let given = $state(0);
  let asking = $state(false);
  let error = $state<string | null>(null);
  let seen = $state(!document.hidden);

  const pairing = $derived(app.status?.pairing ?? null);
  const lock = $derived(app.status?.pairing_lock ?? null);
  const leftOf = (p: PairingView): number => p.expires_in_ms - (now - app.pairingAt);
  const locked = $derived(lock ? lock.remaining_secs * 1000 - (now - app.lockAt) : 0);
  const cause = $derived(app.pairingClosed?.cause ?? null);
  /** A code may come by itself: none was tried and failed. */
  const free = $derived(app.status !== null && pairing === null && lock === null && (cause === null || cause === 'expired') && given < MOST && seen && !asking && error === null);

  $effect(() => {
    if (!pairing && !lock) return undefined;
    now = performance.now();
    const id = setInterval(() => (now = performance.now()), 250);
    return () => clearInterval(id);
  });

  $effect(() => {
    if (pairing && leftOf(pairing) <= 0) app.pairingExpired();
    if (lock && locked <= 0) app.pairingLockEnded();
  });

  $effect(() => {
    if (free) void next();
  });

  async function next(): Promise<void> {
    given += 1;
    asking = true;
    const r = await app.startPairing();
    if (!r.ok) error = r.error.message;
    asking = false;
  }

  function ask(): void {
    given = 0;
    error = null;
    void next();
  }

  async function unlock(): Promise<void> {
    const r = await app.unlockPairing();
    error = r.ok ? null : r.error.message;
  }
</script>

<svelte:document onvisibilitychange={() => (seen = !document.hidden)} />

{#if error}<Alert kind="failed" text={say(error)} ondismiss={ask} testid="code-error" />{/if}
{#if locked > 0}
  <div class="stack" data-testid="code-locked">
    <p class="strong">{tr('Too many wrong codes')}</p>
    <p class="muted">
      <Tr text={'A new one comes in {time}. If the wrong ones were yours, go on now. If not, wait: a program on this computer may be guessing.'}>{#snippet time()}<span class="mono strong">{countdown(locked)}</span>{/snippet}</Tr>
    </p>
    <div><button type="button" class="btn btn-outline" data-testid="code-unlock" disabled={app.busy.has('pairing')} onclick={() => void unlock()}>{tr('They were mine')}</button></div>
  </div>
{:else if pairing && leftOf(pairing) > 0}
  <div class="stack" data-testid="code-panel">
    <p class="code" data-testid="setup-code" aria-label={tr('Pairing code {code}', { code: pairing.code.split('').join(' ') })}>
      <span>{codeGroups(pairing.code)[0]}</span><span>{codeGroups(pairing.code)[1]}</span>
    </p>
    <div class="under">
      <span class="time" aria-hidden="true"><span style:transform={`scaleX(${String(Math.max(0, Math.min(1, leftOf(pairing) / pairing.lifetime_ms)))})`}></span></span>
      <CopyButton text={pairing.code} what={tr('Copy the pairing code')} testid="setup-code-copy" />
    </div>
  </div>
{:else if !free && !asking && !error}
  <div class="stack" data-testid="code-ended">
    {#if app.pairingClosed}<p class="muted"><SafeText value={pairingClosedText(app.pairingClosed)} max={300} oneLine /></p>{/if}
    <div><button type="button" class="btn btn-ink" data-testid="code-again" disabled={app.busy.has('pairing')} onclick={ask}>{tr('Show a code')}</button></div>
  </div>
{/if}

<style>
  .stack {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 480px;
  }

  .code {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45em;
    font-family: var(--gm-font-mono);
    font-size: clamp(38px, 7vw, 56px);
    font-weight: var(--gm-weight-strong);
    line-height: 1.1;
    letter-spacing: 0.06em;
  }

  .under {
    display: flex;
    align-items: center;
    gap: var(--gm-space-5);
  }

  .time {
    flex: none;
    width: min(218px, 50%);
    height: 3px;
    background: var(--gm-line);
  }

  .time > span {
    display: block;
    height: 100%;
    background: var(--gm-text-muted);
    transform-origin: left center;
  }
</style>

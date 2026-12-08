<script lang="ts">
  import { onMount } from 'svelte';
  import type { PairResult } from '../../background/link.ts';
  import type { BgToPanel, Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { pairFailureText } from '../lib/text.ts';
  import LinkStatusLine from '../components/LinkStatusLine.svelte';

  let snapshot = $state<Snapshot | null>(null);
  let code = $state('');
  let busy = $state(false);
  let result = $state<PairResult | null>(null);
  let bg: BackgroundLink | null = null;
  let req = 0;

  const valid = $derived(/^\d{6}$/.test(code));

  onMount(() => {
    bg = connectBackground((m: BgToPanel) => {
      if (m.k === 'snapshot') snapshot = m.snapshot;
      else if (m.k === 'pair_result' && m.req === req) {
        busy = false;
        result = m.result;
        if (m.result.ok) code = '';
      }
    });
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

<main data-testid="pairing">
  <h1>Pair with the Galamay app</h1>
  {#if snapshot}
    <LinkStatusLine status={snapshot.link} onRetry={() => bg?.post({ k: 'reconnect' })} />
  {/if}

  <p>In the Galamay app on this computer, start pairing. It shows a six-digit code. Type it here.</p>

  <form onsubmit={submit} class="row">
    <label for="code">Code</label>
    <input
      id="code"
      data-testid="pair-code"
      inputmode="numeric"
      autocomplete="one-time-code"
      maxlength="6"
      value={code}
      oninput={onInput}
      disabled={busy}
    />
    <button class="primary" type="submit" data-testid="pair-submit" disabled={!valid || busy}>{busy ? 'Pairing…' : 'Pair'}</button>
  </form>

  {#if result}
    {#if result.ok}
      <p class="ok" role="status" data-testid="pair-result" data-ok="true">Paired. Galamay is connected to the app.</p>
    {:else}
      <p class="danger-text" role="alert" data-testid="pair-result" data-ok="false" data-reason={result.reason}>
        Pairing failed: {pairFailureText(result.reason, result.message)}
      </p>
    {/if}
  {/if}

  {#if snapshot && snapshot.link.kind !== 'not_paired' && snapshot.link.kind !== 'unauthorized'}
    <p>
      <button data-testid="unpair" onclick={() => bg?.post({ k: 'unpair' })}>Forget this pairing</button>
    </p>
  {/if}

  {#if snapshot && snapshot.providers.length === 0}
    <p class="muted" data-testid="no-providers">This version of Galamay does not support any chat site yet.</p>
  {/if}
</main>

<style>
  main {
    max-width: var(--page-max-width);
  }
  form {
    margin: var(--space-4) 0;
  }
  input {
    width: 8ch;
    font-family: var(--font-mono);
    letter-spacing: var(--space-1);
  }
</style>

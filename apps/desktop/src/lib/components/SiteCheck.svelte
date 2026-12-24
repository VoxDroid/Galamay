<script lang="ts">
  // The check of a chat site's page. Galamay asks the browser whether the
  // page still looks the way the site's adapter expects. When the newest
  // answer for the chat's tab says it does not, one quiet line says so, with
  // "Check again". Otherwise nothing is shown on Status; the opened task
  // offers "Check this site's page". What the check found is said once, in
  // words, and goes away after a while.
  import type { AppState } from '../state.svelte.ts';
  import Alert from './Alert.svelte';
  import { SITE_CHECK_WORDS } from '../text.ts';

  /** How long what a check found stays on screen, in ms. */
  const ANSWER_SHOWN_MS = 30_000;

  let { app, tab, place }: { app: AppState; tab: number | null; place: 'status' | 'detail' } = $props();

  // No report is kept under "null", so a chat without a tab is never failing.
  const failing = $derived(Object.entries(app.probes).some(([at, report]) => at === String(tab) && !report.ok));
  const checking = $derived(tab !== null && app.busy.has(`probe:${String(tab)}`));

  /** What the last check here found: the page is fine, still looks wrong, or no answer came. */
  let answer = $state<'fine' | 'bad' | 'none' | null>(null);
  let error = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => () => clearTimeout(timer));

  async function check(of: number): Promise<void> {
    clearTimeout(timer);
    answer = null;
    error = null;
    const r = await app.checkSite(of);
    if (!r.ok) {
      if (r.error.code !== 'busy') error = r.error.message;
      return;
    }
    answer = r.report === null ? 'none' : r.report.ok ? 'fine' : 'bad';
    timer = setTimeout(() => (answer = null), ANSWER_SHOWN_MS);
  }
</script>

<!-- A connected program has a tab number below zero and no page to check. -->
{#if tab !== null && tab >= 0 && (failing || answer === 'fine' || answer === 'none' || checking || error !== null || place === 'detail')}
  <div class="site-check" data-testid="site-check" data-state={failing ? 'failing' : 'fine'}>
    {#if failing}
      <p class="sm muted" data-testid="site-check-warning">{SITE_CHECK_WORDS.warning}</p>
    {/if}
    {#if checking}
      <p class="sm muted" role="status" data-testid="site-check-checking">{SITE_CHECK_WORDS.checking}</p>
    {:else if answer === 'fine'}
      <p class="sm muted" role="status" data-testid="site-check-answer">{SITE_CHECK_WORDS.fine}</p>
    {:else if answer === 'none'}
      <p class="sm muted" role="status" data-testid="site-check-answer">{SITE_CHECK_WORDS.noAnswer}</p>
    {/if}
    {#if failing || place === 'detail'}
      <div>
        <button type="button" class="text-btn sm" data-testid="site-check-run" disabled={checking} onclick={() => void check(tab)}
          >{failing ? SITE_CHECK_WORDS.again : SITE_CHECK_WORDS.start}</button
        >
      </div>
    {/if}
    {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="site-check-error" />{/if}
  </div>
{/if}

<style>
  .site-check {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }
</style>

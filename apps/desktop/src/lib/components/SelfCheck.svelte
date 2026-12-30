<script lang="ts">
  // The self-check: Galamay tries what it needs and says line by line what
  // works, what is left to do and what does not work. It runs by itself once
  // on Home when the setup is finished and nothing was done yet (`auto`);
  // later it is a button under "Connection details".
  import { onMount } from 'svelte';
  import type { AppState, Screen } from '../state.svelte.ts';
  import { SELF_CHECK_LOOK, SELF_CHECK_WORDS } from '../text.ts';
  import Alert from './Alert.svelte';
  import Chip from './Chip.svelte';
  import SafeText from './SafeText.svelte';
  import { say } from '../../generated/i18n/tr.ts';

  /** `without`: lines that get no way on, because this page is where it would lead. */
  let { app, go, auto = false, without = [] }: { app: AppState; go: (s: Screen) => void; auto?: boolean; without?: readonly string[] } = $props();

  const lines = $derived(app.selfCheck);
  const running = $derived(app.busy.has('self-check'));
  let error = $state<string | null>(null);

  async function check(): Promise<void> {
    error = null;
    const r = await app.runSelfCheck();
    if (!r.ok && r.error.code !== 'busy') error = r.error.message;
  }

  onMount(() => {
    if (auto && app.selfCheck === null) void check();
  });
</script>

<div class="self-check" data-testid="self-check">
  <p class="muted sm" role="status" data-testid="self-check-summary">
    {running ? SELF_CHECK_WORDS.running : lines === null ? SELF_CHECK_WORDS.what : lines.every((l) => l.state === 'ok') ? SELF_CHECK_WORDS.fine : SELF_CHECK_WORDS.notAll}
  </p>
  {#if lines !== null}
    <ul data-testid="self-check-lines">
      {#each lines as l (l.check)}
        {@const place = SELF_CHECK_WORDS.places[l.check]}
        <li data-testid={`self-check-${l.check}`} data-state={l.state}>
          <Chip look={SELF_CHECK_LOOK[l.state]} />
          <div class="words">
            <p class="strong">{SELF_CHECK_WORDS.names[l.check]}</p>
            <p class="muted sm detail"><SafeText value={say(l.detail)} max={800} /></p>
            {#if l.state !== 'ok' && place && !without.includes(l.check)}
              <button type="button" class="text-btn sm" onclick={() => go(place.screen)}>{place.label}</button>
            {/if}
          </div>
        </li>
      {/each}
    </ul>
  {/if}
  {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="self-check-error" />{/if}
  <div>
    <button type="button" class="btn btn-outline" data-testid="self-check-run" disabled={running} onclick={() => void check()}
      >{lines === null ? SELF_CHECK_WORDS.start : SELF_CHECK_WORDS.again}</button
    >
  </div>
</div>

<style>
  .self-check {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
    min-width: 0;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  li {
    display: grid;
    /* Every chip has the room of the longest word, so the words line up. */
    grid-template-columns: minmax(7.5rem, max-content) minmax(0, 1fr);
    align-items: start;
    justify-items: start;
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .words {
    min-width: 0;
  }

  /* The link's words begin where the line's do. */
  .words .text-btn {
    margin-left: calc(-1 * var(--gm-space-1));
  }

  .detail {
    overflow-wrap: anywhere;
  }
</style>

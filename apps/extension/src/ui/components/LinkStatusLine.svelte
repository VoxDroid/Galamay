<script lang="ts">
  import type { LinkStatus } from '../../background/link.ts';
  import { OTHER_BROWSER, linkNeedsPairing, linkStatusText } from '../lib/text.ts';
  import { proseParts } from '../lib/visible.ts';
  import Glyph from './Glyph.svelte';
  import Pieces from './Pieces.svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    status,
    onPair,
    onRetry,
  }: { status: LinkStatus; onPair?: () => void; onRetry?: () => void } = $props();

  const needsPairing = $derived(linkNeedsPairing(status));
  const canRetry = $derived(status.kind === 'app_not_found' || status.kind === 'disconnected');
  const connected = $derived(status.kind === 'connected');
  const found = $derived(status.kind === 'app_not_found' || status.kind === 'disconnected' ? status.found : undefined);
  // The sentence can carry the app's version or an error from the app.
  const text = $derived(proseParts(linkStatusText(status)));
  // Nothing answered: the app may be closed, or may be with another browser now.
  const unsure = $derived(status.kind === 'app_not_found' && status.found === 'nothing' && status.unconfirmed !== true);
</script>

<div class="status" data-testid="link-status" data-kind={status.kind} data-found={found}>
  <span class="line" class:connected>
    <Glyph name={connected ? 'connected' : 'disconnected'} size={16} />
    <span class="sm untrusted" data-testid="link-status-text"><Pieces pieces={text} /></span>
  </span>
  {#if (needsPairing && onPair) || (canRetry && onRetry)}
    <span class="actions">
      {#if needsPairing && onPair}
        <button type="button" class="btn btn-ink" onclick={onPair} data-testid="open-pairing"><Glyph name="pair" size={16} />{` ${tr('Pair with the app')}`}</button>
      {/if}
      {#if canRetry && onRetry}
        <button type="button" class="text-btn sm" onclick={onRetry} data-testid="retry">{tr('Try now')}</button>
      {/if}
    </span>
  {/if}
  {#if unsure}
    <details class="sm" data-testid="still-not">
      <summary>{tr('Still not connecting?')}</summary>
      <p class="muted">{OTHER_BROWSER}</p>
    </details>
  {/if}
</div>

<style>
  /* The line and what there is to do about it share a row where they fit. */
  .status {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-2) var(--gm-space-4);
    min-width: 0;
  }

  .status > details {
    flex-basis: 100%;
  }

  .line {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    color: var(--gm-text-muted);
    min-width: 0;
  }

  .line > :global(svg) {
    margin-top: 1px;
  }

  .line.connected {
    color: var(--gm-status-done-fg);
    font-weight: var(--gm-weight-strong);
  }

  summary {
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }
</style>

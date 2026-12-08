<script lang="ts">
  import type { LinkStatus } from '../../background/link.ts';
  import { linkStatusText } from '../lib/text.ts';
  import { proseParts } from '../lib/visible.ts';
  import Glyph from './Glyph.svelte';
  import Pieces from './Pieces.svelte';

  let {
    status,
    onPair,
    onRetry,
  }: { status: LinkStatus; onPair?: () => void; onRetry?: () => void } = $props();

  const needsPairing = $derived(
    status.kind === 'not_paired' ||
      status.kind === 'old_pairing' ||
      status.kind === 'pairing_failed' ||
      ((status.kind === 'app_not_found' || status.kind === 'disconnected') && status.found === 'other_app'),
  );
  const canRetry = $derived(status.kind === 'app_not_found' || status.kind === 'disconnected');
  const connected = $derived(status.kind === 'connected');
  const found = $derived(status.kind === 'app_not_found' || status.kind === 'disconnected' ? status.found : undefined);
  // The sentence can carry the app's version or an error from the app.
  const text = $derived(proseParts(linkStatusText(status)));
</script>

<div class="status" data-testid="link-status" data-kind={status.kind} data-found={found}>
  <span class="line" class:connected>
    <Glyph name={connected ? 'connected' : 'disconnected'} size={16} />
    <span class="sm untrusted" data-testid="link-status-text"><Pieces pieces={text} /></span>
  </span>
  {#if (needsPairing && onPair) || (canRetry && onRetry)}
    <span class="actions">
      {#if needsPairing && onPair}
        <button type="button" class="btn btn-ink" onclick={onPair} data-testid="open-pairing"><Glyph name="pair" size={16} /> Pair with the app</button>
      {/if}
      {#if canRetry && onRetry}
        <button type="button" class="text-btn sm" onclick={onRetry} data-testid="retry">Try now</button>
      {/if}
    </span>
  {/if}
</div>

<style>
  .status {
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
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

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }
</style>

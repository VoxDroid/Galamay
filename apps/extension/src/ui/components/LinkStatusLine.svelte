<script lang="ts">
  import type { LinkStatus } from '../../background/link.ts';
  import { linkStatusText } from '../lib/text.ts';

  let {
    status,
    onPair,
    onRetry,
  }: { status: LinkStatus; onPair?: () => void; onRetry?: () => void } = $props();

  const needsPairing = $derived(status.kind === 'not_paired' || status.kind === 'unauthorized' || status.kind === 'pairing_failed');
  const canRetry = $derived(status.kind === 'app_not_running' || status.kind === 'disconnected');
</script>

<div class="row status" data-testid="link-status" data-kind={status.kind}>
  <span class="dot dot-{status.kind}" aria-hidden="true"></span>
  <span data-testid="link-status-text">{linkStatusText(status)}</span>
  {#if needsPairing && onPair}
    <button onclick={onPair} data-testid="open-pairing">Pair</button>
  {/if}
  {#if canRetry && onRetry}
    <button onclick={onRetry} data-testid="retry">Try now</button>
  {/if}
</div>

<style>
  .status {
    margin-bottom: var(--space-4);
  }
  .dot {
    width: var(--space-3);
    height: var(--space-3);
    border-radius: var(--radius-round);
    background: var(--color-muted);
    flex: none;
  }
  .dot-connected {
    background: var(--color-ok);
  }
  .dot-app_not_running,
  .dot-disconnected,
  .dot-pairing_failed,
  .dot-unauthorized {
    background: var(--color-danger);
  }
</style>

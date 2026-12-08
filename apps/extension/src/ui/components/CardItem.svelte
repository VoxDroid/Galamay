<script lang="ts">
  // Card content comes from the user's computer and from model output.
  // It is rendered only through text interpolation, never as HTML.
  import type { Card } from '../../shared/protocol.ts';
  import { cardStatusText, diffLines } from '../lib/text.ts';

  let { card }: { card: Card } = $props();
</script>

<li class="card" data-testid="card" data-card-id={card.id} data-status={card.status}>
  <div class="row head">
    <span class="tool">{card.tool}</span>
    <span class="status status-{card.status}" data-testid="card-status">{cardStatusText(card.status)}</span>
  </div>
  <p class="summary" data-testid="card-summary">{card.summary}</p>
  {#if card.detail}
    {#if card.detail.kind === 'error'}
      <p class="danger-text" data-testid="card-detail">{card.detail.text ?? ''}</p>
    {:else if card.detail.kind === 'diff'}
      <pre class="diff" data-testid="card-detail">{#each diffLines(card.detail.text ?? '') as d, i (i)}<span class="diff-{d.kind}">{d.line}
</span>{/each}</pre>
    {:else if card.detail.kind === 'list'}
      {#if card.detail.text}<p data-testid="card-detail">{card.detail.text}</p>{/if}
      <ul class="items" data-testid="card-items">
        {#each card.detail.items ?? [] as item, i (i)}
          <li>{item}</li>
        {/each}
      </ul>
    {:else}
      <pre data-testid="card-detail">{card.detail.text ?? ''}</pre>
    {/if}
  {/if}
  {#if card.raw}
    <details>
      <summary>View raw</summary>
      <pre data-testid="card-raw">{card.raw}</pre>
    </details>
  {/if}
</li>

<style>
  .card {
    border: var(--border-width) solid var(--color-border);
    border-radius: var(--radius-medium);
    padding: var(--space-3);
    margin-bottom: var(--space-3);
  }
  .head {
    justify-content: space-between;
  }
  .tool {
    font-family: var(--font-mono);
    font-size: var(--font-size-small);
  }
  .status {
    font-size: var(--font-size-small);
    color: var(--color-muted);
  }
  .status-done {
    color: var(--color-ok);
  }
  .status-failed,
  .status-blocked,
  .status-denied {
    color: var(--color-danger);
  }
  .status-needs_approval {
    color: var(--color-warn);
  }
  .summary {
    margin: var(--space-2) 0;
    overflow-wrap: anywhere;
  }
  .items {
    margin: 0;
    padding-left: var(--space-5);
    max-height: var(--pre-max-height);
    overflow: auto;
    overflow-wrap: anywhere;
  }
  .diff-add {
    background: var(--color-diff-add-bg);
  }
  .diff-del {
    background: var(--color-diff-del-bg);
  }
</style>

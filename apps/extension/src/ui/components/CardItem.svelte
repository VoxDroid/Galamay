<script lang="ts">
  // One tool card. Its content comes from the user's computer, the engine and
  // the AI: it is rendered only as text, with hidden and direction-changing
  // characters shown as marked escapes, never as HTML.
  import type { Card } from '../../shared/protocol.ts';
  import { CARD_LOOK, diffLines, toolInfo } from '../lib/text.ts';
  import { nativePathsIn, proseParts, rawParts } from '../lib/visible.ts';
  import Chip from './Chip.svelte';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import Pieces from './Pieces.svelte';
  import RawText from './RawText.svelte';
  import SafeText from './SafeText.svelte';

  /**
   * `paths`: the paths the app named for this task. They are used only when
   * the card does not list its own (`card.paths`, section 3), to show the
   * paths its summary and notes name with the system's separators.
   */
  let { card, paths = [] }: { card: Card; paths?: readonly string[] } = $props();

  const named = $derived(card.paths !== undefined && card.paths.length > 0 ? card.paths : paths);
  const look = $derived(CARD_LOOK[card.status]);
  const tool = $derived(toolInfo(card.tool));
  let showRaw = $state(false);
</script>

<li class="card reach" data-palette={look.palette} data-testid="card" data-card-id={card.id} data-status={card.status} data-paths-from={named === paths ? 'task' : 'card'}>
  <header class="head">
    <span class="tool-glyph"><Glyph name={tool.glyph} size={16} /></span>
    <span class="strong sm tool untrusted"><Pieces pieces={proseParts(tool.words, true)} /></span>
    <span class="spacer"></span>
    <Chip {look} testid="card-status" />
  </header>

  <p class="sm summary"><SafeText value={nativePathsIn(card.summary, named)} max={400} testid="card-summary" /></p>

  {#if card.detail}
    {#if card.detail.kind === 'error'}
      <p class="sm error" data-testid="card-detail"><Glyph name="failed" size={16} /><SafeText value={nativePathsIn(card.detail.text ?? '', named)} max={800} /></p>
    {:else if card.detail.kind === 'diff'}
      <pre class="mono well block diff" data-testid="card-detail">{#each diffLines(card.detail.text ?? '') as d, i (i)}<span
            class="diff-{d.kind}"><Pieces pieces={rawParts(d.line)} />
</span>{/each}</pre>
    {:else if card.detail.kind === 'list'}
      {#if card.detail.text}<p class="sm" data-testid="card-detail"><SafeText value={nativePathsIn(card.detail.text, [...named, ...(card.detail.items ?? [])])} max={400} /></p>{/if}
      <ul class="plain well items" data-testid="card-items">
        {#each card.detail.items ?? [] as item, i (i)}
          <li><PathText value={item} /></li>
        {/each}
      </ul>
    {:else}
      <RawText value={card.detail.text ?? ''} testid="card-detail" />
    {/if}
  {/if}

  {#if card.raw}
    <div class="raw-row">
      <button type="button" class="text-btn sm" aria-expanded={showRaw} onclick={() => (showRaw = !showRaw)}
        ><Glyph name="view-raw" size={16} />{showRaw ? 'Hide raw' : 'View raw'}</button
      >
    </div>
    {#if showRaw}
      <RawText value={card.raw} testid="card-raw" label="The exact text exchanged with the chat" />
    {/if}
  {/if}
</li>

<style>
  .card {
    display: grid;
    gap: var(--gm-space-3);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .tool-glyph {
    color: var(--gm-text-muted);
    display: inline-flex;
  }

  .tool {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  .summary {
    min-width: 0;
  }

  .error {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .error > :global(svg) {
    margin-top: 1px;
  }

  .block {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 18em;
    overflow: auto;
    unicode-bidi: isolate;
    direction: ltr;
  }

  .diff {
    padding-left: 0;
    padding-right: 0;
  }

  .diff > span {
    display: block;
    padding: 0 var(--gm-space-4);
  }

  .diff-add {
    background: var(--gm-diff-add-bg);
    color: var(--gm-diff-add-fg);
  }

  .diff-del {
    background: var(--gm-diff-del-bg);
    color: var(--gm-diff-del-fg);
  }

  .items {
    display: grid;
    gap: var(--gm-space-1);
    max-height: 18em;
    overflow: auto;
  }

  .raw-row {
    display: flex;
    justify-content: flex-end;
  }

  .raw-row .text-btn {
    min-height: 0;
  }
</style>

<script lang="ts">
  // One tool card. Its content comes from the user's computer, the engine and
  // the AI: it is rendered only as text, with hidden and direction-changing
  // characters shown as marked escapes, never as HTML.
  import type { Card } from '../../shared/protocol.ts';
  import { CARD_LOOK, diffLines, skipCause, toolInfo } from '../lib/text.ts';
  import { allowedByModeText } from '../../shared/approval-modes.ts';
  import { nativePathsIn, proseParts, rawParts } from '../lib/visible.ts';
  import Chip from './Chip.svelte';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import Pieces from './Pieces.svelte';
  import RawText from './RawText.svelte';
  import SafeText from './SafeText.svelte';
  import { say, sayFirstLine, tr } from '../../generated/i18n/tr.ts';

  /**
   * `paths`: the paths the app named for this task. They are used only when
   * the card does not list its own (`card.paths`, section 3), to show the
   * paths its summary and notes name with the system's separators.
   * `cards`: the task's cards, to name the call a skipped card was skipped after.
   */
  let {
    card,
    paths = [],
    cards = [],
    stopCall,
  }: {
    card: Card;
    paths?: readonly string[];
    cards?: readonly Card[];
    /** Stops this call while it runs (a tool of a server the user connected); absent: no Stop. */
    stopCall?: (() => void) | undefined;
  } = $props();

  const named = $derived(card.paths !== undefined && card.paths.length > 0 ? card.paths : paths);
  const look = $derived(CARD_LOOK[card.status]);
  const tool = $derived(toolInfo(card.tool));
  const cause = $derived(skipCause(card, cards));
  // The app's own note on such a card ("Not run, because call ... did not succeed.") names only the call id: the line above replaces it.
  const detail = $derived(cause !== null && card.detail?.kind === 'error' && (card.detail.text ?? '').startsWith('Not run') ? undefined : card.detail);
  // The app's own sentences are translated where drawn; what a command, a file or a server gave stays as it is.
  const COMMANDS = /^proc\.(run|restart|shell)$/;
  const FILE_CHANGES = /^fs\.(write|edit|mkdir|copy|move|delete|replace|patch|restore)$/;
  const nothingRan = $derived(['waiting', 'needs_approval', 'blocked', 'denied', 'skipped'].includes(card.status));
  const text = $derived.by(() => {
    const own = detail?.text ?? '';
    // How the command ended, then its last output, which is never shown as if the app had said it.
    if (COMMANDS.test(card.tool) && (detail?.kind === 'error' || detail?.kind === 'text')) return sayFirstLine(own);
    if (detail?.kind === 'error') return card.tool.startsWith('mcp.') ? own : sayFirstLine(own);
    if (detail?.kind === 'list') return say(own);
    return detail?.kind === 'text' && (nothingRan || FILE_CHANGES.test(card.tool)) ? say(own) : own;
  });
  let showRaw = $state(false);
  // A call the approval mode let go ahead without asking says so, once: not when the app's own detail already does.
  const byMode = $derived(
    card.allowed_by_mode !== undefined && !(card.detail?.text ?? '').includes('Allowed without asking') ? allowedByModeText(card.allowed_by_mode) : null,
  );
</script>

<li class="card reach" data-palette={look.palette} data-testid="card" data-card-id={card.id} data-status={card.status} data-paths-from={named === paths ? 'task' : 'card'}>
  <header class="head">
    <span class="tool-glyph"><Glyph name={tool.glyph} size={16} /></span>
    <span class="strong sm tool untrusted"><Pieces pieces={proseParts(tool.words, true)} /></span>
    <span class="spacer"></span>
    <Chip {look} testid="card-status" />
    {#if stopCall && card.status === 'running' && card.tool.startsWith('mcp.')}
      <button type="button" class="btn btn-outline" data-testid="stop-call" onclick={stopCall}>{tr('Stop')}</button>
    {/if}
  </header>

  <p class="sm summary"><SafeText value={nativePathsIn(say(card.summary), named)} max={400} testid="card-summary" /></p>
  {#if byMode}<p class="sm by-mode" data-testid="card-by-mode" data-mode={card.allowed_by_mode}>{byMode}</p>{/if}
  {#if cause}
    <p class="sm" data-testid="card-skipped-after" data-after={cause.callId}>
      {`${cause.words} `}{#if cause.summary !== null}<SafeText value={nativePathsIn(say(cause.summary), named)} max={400} />{:else}<SafeText value={cause.callId} max={64} />{/if}
    </p>
  {/if}

  {#if detail}
    {#if detail.kind === 'error'}
      <p class="sm error" data-testid="card-detail"><Glyph name="failed" size={16} /><SafeText value={nativePathsIn(text, named)} max={800} /></p>
    {:else if detail.kind === 'diff'}
      <pre class="mono well block diff" data-testid="card-detail">{#each diffLines(detail.text ?? '') as d, i (i)}<span
            class={`diff-${d.kind}`}><Pieces pieces={rawParts(d.line)} />
</span>{/each}</pre>
    {:else if detail.kind === 'list'}
      {#if detail.text}<p class="sm" data-testid="card-detail"><SafeText value={nativePathsIn(text, [...named, ...(detail.items ?? [])])} max={400} /></p>{/if}
      <ul class="plain well items" data-testid="card-items">
        {#each detail.items ?? [] as item, i (i)}
          <li><PathText value={item} /></li>
        {/each}
      </ul>
    {:else}
      <RawText value={text} testid="card-detail" />
    {/if}
  {/if}

  {#if card.raw}
    <div class="raw-row">
      <button type="button" class="text-btn sm" aria-expanded={showRaw} onclick={() => (showRaw = !showRaw)}
        ><Glyph name="view-raw" size={16} />{showRaw ? tr('Hide raw') : tr('View raw')}</button
      >
    </div>
    {#if showRaw}
      <RawText value={card.raw} testid="card-raw" label={tr('The exact text exchanged with the chat')} />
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
    overflow-wrap: anywhere;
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

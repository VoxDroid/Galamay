<script lang="ts">
  // One step. A finished one is one line (glyph, short words, what it was
  // about) that opens on click; running, failed, blocked, denied and asking
  // ones start open. Its content comes from the user's computer, the engine
  // and the AI: it is rendered only as text, with hidden and
  // direction-changing characters shown as marked escapes, never as HTML.
  import type { Card } from '../../shared/protocol.ts';
  import { CARD_LOOK, diffLines, skipCause, toolInfo } from '../lib/text.ts';
  import { allowedByModeText } from '../../shared/approval-modes.ts';
  import { baseName, commonFolder, nativePath, nativePathsIn, proseParts, rawParts } from '../lib/visible.ts';
  import Chip from './Chip.svelte';
  import Glyph from './Glyph.svelte';
  import PathText from './PathText.svelte';
  import Pieces from './Pieces.svelte';
  import RawText from './RawText.svelte';
  import SafeText from './SafeText.svelte';
  import { say, sayFirstLine, tr, trn } from '../../generated/i18n/tr.ts';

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
  /** The steps that start open: what runs, asks or went wrong. */
  const OPEN = ['running', 'needs_approval', 'failed', 'blocked', 'denied'];
  const startsOpen = $derived(OPEN.includes(card.status));
  // The line names the files of a file tool; any other step is named by its summary.
  const FILE_TOOLS = /^(fs\.|notebook\.|git\.worktree)/;
  const about = $derived.by(() => {
    const own = card.paths ?? [];
    if (!FILE_TOOLS.test(card.tool) || own.length === 0) return nativePathsIn(say(card.summary), named);
    const names = own.slice(0, 2).map(baseName).join(', ');
    return own.length > 2 ? `${names}, ${trn(own.length - 2, '{n} more', '{n} more')}` : names;
  });
  // A list of whole paths names the folder they share once.
  const folder = $derived(detail?.kind === 'list' && (detail.items ?? []).every((i) => /^([A-Za-z]:)?[\\/]/.test(i)) ? commonFolder(detail.items ?? []) : null);
  // A call the approval mode let go ahead without asking says so, once: not when the app's own detail already does.
  const byMode = $derived(
    card.allowed_by_mode !== undefined && !(card.detail?.text ?? '').includes('Allowed without asking') ? allowedByModeText(card.allowed_by_mode) : null,
  );
</script>

<li class="card reach" data-palette={look.palette} data-testid="card" data-card-id={card.id} data-status={card.status} data-paths-from={named === paths ? 'task' : 'card'}>
  <details open={startsOpen}>
    <summary class="line">
      <span class="tool-glyph"><Glyph name={tool.glyph} size={16} /></span>
      <span class="strong sm tool untrusted"><Pieces pieces={proseParts(tool.words, true)} /></span>
      <span class="sm about muted"><SafeText value={about} max={160} oneLine testid="card-about" /></span>
      {#if card.status === 'done'}
        <span class="visually-hidden" data-testid="card-status">{look.word}</span>
      {:else}
        <Chip {look} testid="card-status" />
      {/if}
    </summary>
    <div class="body">
      {#if stopCall && card.status === 'running' && card.tool.startsWith('mcp.')}
        <button type="button" class="btn btn-outline stop-call" data-testid="stop-call" onclick={stopCall}>{tr('Stop')}</button>
      {/if}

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
          {#if folder}<p class="sm muted" data-testid="card-folder">{`${tr('In')} `}<PathText value={folder.folder} /></p>{/if}
          <ul class="plain well items" data-testid="card-items">
            {#each folder?.names ?? detail.items ?? [] as item, i (i)}
              <li><PathText value={folder ? nativePath(item) : item} /></li>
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
    </div>
  </details>
</li>

<style>
  .card {
    padding-top: var(--gm-space-2);
    padding-bottom: var(--gm-space-2);
  }

  .line {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-width: 0;
    min-height: var(--gm-hit-min);
    cursor: pointer;
    list-style: none;
  }

  .line::-webkit-details-marker {
    display: none;
  }

  .line:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
    border-radius: var(--gm-radius-sm);
  }

  .tool-glyph {
    color: var(--gm-text-muted);
    display: inline-flex;
  }

  /* The words stay whole: what it was about gives up its room first. */
  .tool {
    flex: 0 0 auto;
    max-width: 65%;
    overflow-wrap: anywhere;
  }

  /* What it was about: one line, the rest cut with an ellipsis; the whole of it is inside. */
  .about {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .about > :global(.safe) {
    display: block;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .about > :global(button) {
    display: none;
  }

  /* An open step says what it was about inside. */
  details[open] > .line > .about {
    visibility: hidden;
  }

  .body {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-2) 0;
    min-width: 0;
  }

  .stop-call {
    justify-self: start;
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

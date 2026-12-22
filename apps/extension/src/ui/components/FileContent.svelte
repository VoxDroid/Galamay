<script lang="ts">
  // The text a call writes, as the app sent it with the preview (protocol
  // section 3, `content`): a new file's first lines, or the changed lines of
  // an existing file with a few unchanged lines around each change and a line
  // in place of each longer unchanged run. Added and removed lines are marked
  // by a sign and a word for screen readers, not only by colour. The texts
  // are plain text, never markup, and a hidden or direction-changing
  // character is shown as a marked escape, as in every raw text. When the
  // app left lines out or cut one, a plain line says not all of it is shown.
  import type { ContentLine, FileContent } from '../../shared/protocol.ts';
  import { plural } from '../lib/text.ts';
  import { rawParts } from '../lib/visible.ts';
  import Glyph from './Glyph.svelte';
  import Pieces from './Pieces.svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let { content }: { content: FileContent } = $props();

  const SIGN: Record<ContentLine['op'], string> = { add: '+', del: '-', same: '', gap: '' };
  const WORD: Record<ContentLine['op'], string> = { add: 'Added: ', del: 'Removed: ', same: 'Unchanged: ', gap: '' };

  const counts = $derived(
    content.kind === 'new'
      ? `${plural(content.added, 'line', 'lines')} in the new file.`
      : `${plural(content.added, 'line', 'lines')} added, ${plural(content.removed, 'line', 'lines')} removed.`,
  );
  const number = (l: ContentLine): number | undefined => (l.op === 'del' ? l.old : l.new);
</script>

<div class="content" data-testid="approval-content" data-kind={content.kind} data-complete={content.complete ? 'true' : 'false'}>
  <p class="sm">
    <span class="strong">{content.kind === 'new' ? 'What it writes:' : 'What it changes in the file:'}</span>
    <span data-testid="content-counts">{counts}</span>
  </p>
  {#if content.kind === 'summary'}
    <p class="sm muted" data-testid="content-summary">{tr('The change is not shown line by line: it is too large, or the file is not text.')}</p>
  {:else if content.lines.length > 0}
    <ol class="plain lines" data-testid="content-lines">
      {#each content.lines as line, i (i)}
        <li class="line" data-op={line.op} data-testid="content-line">
          {#if line.op === 'gap' && line.text.startsWith('File ')}
            <!-- A change across several files: each file's lines follow its own heading. -->
            <span class="file-head strong" role="heading" aria-level="4" data-testid="content-file"><Pieces pieces={rawParts(line.text)} /></span>
          {:else if line.op === 'gap'}
            <span class="gap muted"><Pieces pieces={rawParts(line.text)} /></span>
          {:else}
            <span class="num muted" aria-hidden="true">{number(line) ?? ''}</span>
            <span class="sign" aria-hidden="true">{SIGN[line.op]}</span>
            <span class="text"><span class="visually-hidden">{WORD[line.op]}</span><Pieces pieces={rawParts(line.text)} /></span>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}
  {#if !content.complete}
    <p class="sm partial" data-testid="content-incomplete">
      <Glyph name="blocked" size={16} /><span>{tr('Not all of it is shown: the app left lines out or cut a long line.')}</span>
    </p>
  {/if}
</div>

<style>
  .content {
    display: grid;
    gap: var(--gm-space-2);
    margin-top: var(--gm-space-2);
    padding-left: var(--gm-space-3);
    border-left: var(--gm-border-hair) solid var(--gm-line-strong);
    min-width: 0;
  }

  .lines {
    display: grid;
    unicode-bidi: isolate;
    direction: ltr;
    min-width: 0;
    font-family: var(--gm-font-mono);
    font-size: var(--gm-size-xs);
    line-height: var(--gm-leading-xs);
  }

  .line {
    display: grid;
    grid-template-columns: auto 1.25ch 1fr;
    gap: var(--gm-space-2);
    padding: 0 var(--gm-space-1);
    min-width: 0;
  }

  .line[data-op='add'] {
    background: var(--gm-status-done-bg);
    color: var(--gm-status-done-fg);
  }

  .line[data-op='del'] {
    background: var(--gm-accent-tint);
    color: var(--gm-accent-strong);
  }

  .num {
    min-width: 3ch;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .sign {
    font-weight: var(--gm-weight-strong);
  }

  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    min-width: 0;
  }

  .gap {
    grid-column: 1 / -1;
    font-style: italic;
  }

  .file-head {
    grid-column: 1 / -1;
    margin-top: var(--gm-space-2);
    font-family: var(--gm-font-text);
    overflow-wrap: anywhere;
  }

  .partial {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-2);
  }

  .partial > :global(svg) {
    flex: none;
    margin-top: 1px;
  }
</style>

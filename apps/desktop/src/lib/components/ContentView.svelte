<script lang="ts">
  // What a call writes, as the engine shows it (protocol section 3,
  // `content`): the first lines of a new file, or the changed lines of a
  // file with a little context. An added line is marked "+", a removed one
  // "-", each with a word for screen readers, so colour is never the only
  // sign. Lines left out in between show as a gap. All of it is plain text.
  import type { ContentPreview } from '../types.ts';
  import SafeText from './SafeText.svelte';

  import type { Action } from 'svelte/action';
  import { say, tr, trn } from '../../generated/i18n/tr.ts';

  /** `end`: marks the end of the lines' box, for an approval that unlocks once it was on screen. */
  let { content, end }: { content: ContentPreview; end?: Action<Element> } = $props();

  const heading = $derived(
    content.kind === 'new'
      ? tr('The start of the new file')
      : content.kind === 'diff'
        ? tr('The changed lines: {added}, {removed}', {
            added: trn(content.added, '{n} line added', '{n} lines added'),
            removed: trn(content.removed, '{n} line removed', '{n} lines removed'),
          })
        : tr('What is written'),
  );
  const MARK = { add: '+', del: '-', same: ' ', gap: '' } as const;
  const WORD = { add: `${tr('Added:')} `, del: `${tr('Removed:')} `, same: '', gap: '' } as const;
</script>

<div class="content" data-testid="content-preview" data-kind={content.kind}>
  <p class="strong sm">{heading}</p>
  {#if content.lines.length === 0}
    <p class="muted sm" data-testid="content-none">{tr('No lines to show; the line above says what is written.')}</p>
  {:else}
    <ol class="lines mono sm" aria-label={heading}>
      {#each content.lines as l, i (i)}
        {#if l.op === 'gap'}
          <li class="gap muted" data-op="gap"><SafeText value={say(l.text)} max={200} /></li>
        {:else}
          <li class="ln" data-op={l.op}>
            <span class="num faint" aria-hidden="true">{l.new ?? l.old ?? ''}</span>
            <span class="mark" aria-hidden="true">{MARK[l.op]}</span>
            <span class="text"><span class="visually-hidden">{WORD[l.op]}</span><SafeText value={l.text} max={2000} /></span>
          </li>
        {/if}
      {/each}
      {#if end}<li class="end" aria-hidden="true" use:end></li>{/if}
    </ol>
  {/if}
  {#if !content.complete}
    <p class="sm strong" data-testid="content-incomplete">{tr('Not all of it is shown.')}</p>
  {/if}
</div>

<style>
  .content {
    display: grid;
    gap: var(--gm-space-2);
  }

  .lines {
    margin: 0;
    padding: var(--gm-space-2) 0;
    list-style: none;
    max-height: 320px;
    overflow: auto;
    border: var(--gm-border-hair) solid var(--gm-line);
    border-radius: var(--gm-radius-sm);
    background: var(--gm-sunk);
    font-size: var(--gm-size-mono);
    line-height: var(--gm-leading-mono);
  }

  .end {
    height: 1px;
  }

  .ln {
    display: grid;
    grid-template-columns: 4ch 2ch 1fr;
    padding: 0 var(--gm-space-3);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  /* The text of a file: its spaces and indentation are part of what is approved. */
  .text :global(.untrusted) {
    white-space: pre-wrap;
  }

  .ln[data-op='add'] {
    background: var(--gm-diff-add-bg);
    color: var(--gm-diff-add-fg);
  }

  .ln[data-op='del'] {
    background: var(--gm-diff-del-bg);
    color: var(--gm-diff-del-fg);
  }

  .num {
    text-align: right;
    padding-right: var(--gm-space-2);
  }

  .mark {
    font-weight: var(--gm-weight-strong);
  }

  .gap {
    padding: var(--gm-space-1) var(--gm-space-3);
    font-style: italic;
  }
</style>

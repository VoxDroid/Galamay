<script lang="ts">
  // A "Copy" text button. It copies `text` (the text as the screen shows it,
  // with hidden characters as their escapes, never the characters
  // themselves) and says "Copied" for two seconds, or "Not copied" when the
  // system refused. No glyph: the set's `copy` drawing means the file-copy
  // tool, and the two meanings must not share a drawing.
  import { COPIED_SHOWN_MS, copyText } from '../clipboard.ts';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    text,
    what,
    testid,
  }: {
    /** The text, or how to get it when the button is pressed; null copies nothing. */
    text: string | (() => Promise<string | null>);
    /** The button's full name for screen readers, starting with "Copy". */
    what: string;
    testid?: string | undefined;
  } = $props();

  let result = $state<'copied' | 'failed' | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function copy(): Promise<void> {
    clearTimeout(timer);
    const value = typeof text === 'string' ? text : await text();
    result = value !== null && (await copyText(value)) ? 'copied' : 'failed';
    timer = setTimeout(() => (result = null), result === 'copied' ? COPIED_SHOWN_MS : 2 * COPIED_SHOWN_MS);
  }

  $effect(() => () => clearTimeout(timer));
</script>

<span class="copy">
  <button type="button" class="text-btn sm" aria-label={what} data-testid={testid} onclick={() => void copy()}>{tr('Copy')}</button>
  <span class="sm said" role="status" data-testid={testid ? `${testid}-said` : undefined}
    >{result === 'copied' ? tr('Copied') : result === 'failed' ? tr('Not copied') : ''}</span
  >
</span>

<style>
  .copy {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
  }

  .text-btn {
    min-height: 24px;
  }

  .said {
    color: var(--gm-text-muted);
  }
</style>

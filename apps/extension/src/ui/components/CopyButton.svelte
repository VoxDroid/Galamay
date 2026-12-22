<script lang="ts">
  // A "Copy" text button, as in the desktop app. It copies `text` (the text
  // as the panel shows it, with hidden characters as their escapes, never the
  // characters themselves) and says "Copied" for two seconds, or "Not copied"
  // when the browser refused. No glyph: the set's `copy` drawing means the
  // file-copy tool, and the two meanings must not share a drawing.
  import { COPIED_SHOWN_MS, copyText } from '../lib/clipboard.ts';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    text,
    what,
    testid,
  }: {
    text: string;
    /** The button's full name for screen readers, starting with "Copy". */
    what: string;
    testid?: string | undefined;
  } = $props();

  let result = $state<'copied' | 'failed' | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  async function copy(): Promise<void> {
    clearTimeout(timer);
    result = (await copyText(text)) ? 'copied' : 'failed';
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
    min-height: 0;
  }

  .said {
    color: var(--gm-text-muted);
  }
</style>

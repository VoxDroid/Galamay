<script lang="ts">
  // A message about something that did not work, or a plain note. Errors start
  // with the word "Not done" next to the ink blot, so they never rely on colour.
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';

  let {
    text,
    tone = 'error',
    ondismiss,
    testid,
  }: { text: string; tone?: 'error' | 'note'; ondismiss?: (() => void) | undefined; testid?: string | undefined } =
    $props();
</script>

<div class="alert reach" data-tone={tone} role={tone === 'error' ? 'alert' : 'status'} data-testid={testid}>
  <Glyph name={tone === 'error' ? 'failed' : 'waiting'} size={16} />
  <p class="sm">
    {#if tone === 'error'}<span class="strong">Not done. </span>{/if}<SafeText value={text} max={800} />
  </p>
  {#if ondismiss}
    <button type="button" class="text-btn sm" onclick={ondismiss}>Dismiss</button>
  {/if}
</div>

<style>
  .alert {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-left: 3px solid var(--gm-text);
    border-radius: 0 var(--gm-radius-sm) var(--gm-radius-sm) 0;
    min-width: 0;
  }

  .alert[data-tone='note'] {
    border-left-color: var(--gm-line-strong);
  }

  .alert > :global(svg) {
    margin-top: 1px;
  }

  p {
    flex: 1;
    min-width: 0;
  }

  .text-btn {
    min-height: 0;
  }
</style>

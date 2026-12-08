<script lang="ts">
  // A message about something that did not work, or a plain note. Errors
  // carry the ink blot and start with "Not done." so they never rely on
  // colour. The message itself may come from the engine: shown as safe text.
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';

  let {
    text,
    lead = null,
    tone = 'error',
    testid,
    code,
  }: { text: string; lead?: string | null; tone?: 'error' | 'note'; testid?: string | undefined; code?: string | undefined } = $props();
</script>

<div class="alert" data-tone={tone} role={tone === 'error' ? 'alert' : 'status'} data-testid={testid} data-code={code}>
  <Glyph name={tone === 'error' ? 'failed' : 'waiting'} size={16} />
  <p class="sm">
    {#if lead}<span class="strong">{`${lead} `}</span>{/if}<SafeText value={text} max={800} />
  </p>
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
</style>

<script lang="ts">
  // A notice: something that did not happen, an error from the app, or a
  // plain note. Every notice names its kind; its glyph and the words that
  // open it come from ALERT_LOOK alone, so a status glyph always sits next to
  // the words of its state and nothing relies on colour. The message itself
  // may come from the engine: translated where it is a sentence Galamay knows,
  // and shown as safe text. An urgent notice (an error, something not done)
  // has a Copy button for its whole text, as shown.
  import CopyButton from './CopyButton.svelte';
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';
  import { ALERT_LOOK, type AlertKind } from '../lib/text.ts';
  import { piecesText, proseParts } from '../lib/visible.ts';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let {
    kind,
    text,
    testid,
    code,
  }: { kind: AlertKind; text: string; testid?: string | undefined; code?: string | undefined } = $props();

  const look = $derived(ALERT_LOOK[kind]);
  const shown = $derived(say(text));
</script>

<div
  class="alert"
  data-kind={kind}
  data-urgent={look.urgent}
  role={look.urgent ? 'alert' : 'status'}
  data-testid={testid}
  data-code={code}
  data-palette={look.glyph?.palette}
>
  {#if look.glyph}<span class="mark"><Glyph name={look.glyph.name} size={16} /></span>{/if}
  <p class="sm">
    {#if look.lead}<span class="strong">{`${look.lead} `}</span>{/if}<SafeText value={shown} max={800} />
    {#if look.urgent}<CopyButton
        text={`${look.lead ? `${look.lead} ` : ''}${piecesText(proseParts(shown))}`}
        what={tr('Copy the message')}
        testid={testid ? `${testid}-copy` : undefined}
      />{/if}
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

  .alert[data-urgent='false'] {
    border-left-color: var(--gm-line-strong);
  }

  /* A status glyph outside a chip is drawn in its palette's mark colour. */
  .mark {
    display: inline-flex;
    margin-top: 1px;
    color: var(--st-mark);
  }

  p {
    flex: 1;
    min-width: 0;
  }
</style>

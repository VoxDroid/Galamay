<script lang="ts">
  // A notice: an action that did not work, one that did, or a plain note.
  // The caller names the kind; its glyph and lead word come from NOTICE_LOOK,
  // so a failure always starts with the words "Not done." next to the ink
  // blot and never relies on colour, and no glyph is picked freely.
  import Glyph from './Glyph.svelte';
  import SafeText from './SafeText.svelte';
  import type { Snippet } from 'svelte';
  import { NOTICE_LOOK, type NoticeKind } from '../text.ts';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    text,
    kind,
    ondismiss,
    testid,
    children,
  }: {
    /** The sentence; `children` instead where parts of it are set apart. */
    text?: string | undefined;
    kind: NoticeKind;
    ondismiss?: (() => void) | undefined;
    testid?: string | undefined;
    children?: Snippet | undefined;
  } = $props();

  const look = $derived(NOTICE_LOOK[kind]);
</script>

<div class="alert reach" data-kind={kind} role={kind === 'failed' ? 'alert' : 'status'} data-testid={testid}>
  {#if look.glyph}<span class="glyph"><Glyph name={look.glyph} size={16} /></span>{/if}
  <p class="sm">
    {#if look.word}<span class="strong">{`${look.word} `}</span>{/if}{#if children}{@render children()}{:else}<SafeText value={text ?? ''} max={800} />{/if}
  </p>
  {#if ondismiss}
    <button type="button" class="text-btn sm" onclick={ondismiss}>{tr('Dismiss')}</button>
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

  .alert:not([data-kind='failed']) {
    border-left-color: var(--gm-line-strong);
  }

  .glyph {
    display: inline-flex;
    margin-top: 1px;
  }

  [data-kind='failed'] .glyph {
    color: var(--gm-status-failed-mark);
  }

  [data-kind='done'] .glyph {
    color: var(--gm-status-done-mark);
  }

  p {
    flex: 1;
    min-width: 0;
  }

  .text-btn {
    min-height: 0;
  }
</style>

<script lang="ts">
  // Press and hold to confirm, for deletes and replacements. The button fills
  // from left to right while held; letting go early cancels. A click, a tap or
  // a single press of Enter never confirms. Keyboard: hold Enter or Space.
  import Glyph from './Glyph.svelte';
  import type { GlyphName } from '../../generated/glyphs.ts';
  import { tr } from '../../generated/i18n/tr.ts';
  import { holdText } from '../text.ts';

  let {
    label,
    text,
    glyph = null,
    disabled = false,
    // The same time as --gm-dur-hold, which the fill animates over.
    holdMs = 600,
    onconfirm,
    testid,
  }: {
    label: string;
    /** What the button says, whole; left out, it is found by the label. */
    text?: string | undefined;
    glyph?: GlyphName | null;
    disabled?: boolean;
    holdMs?: number;
    onconfirm: () => void;
    testid?: string | undefined;
  } = $props();

  let holding = $state(false);
  let timer: ReturnType<typeof setTimeout> | null = null;

  function enabled(): boolean {
    return !disabled;
  }

  function begin(): void {
    if (disabled || holding) return;
    holding = true;
    timer = setTimeout(() => {
      timer = null;
      holding = false;
      // The button may have been locked while it was held.
      if (enabled()) onconfirm();
    }, holdMs);
  }

  function end(): void {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    holding = false;
  }

  function keydown(e: KeyboardEvent): void {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    if (!e.repeat) begin();
  }

  function keyup(e: KeyboardEvent): void {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    end();
  }

  $effect(() => {
    if (disabled) end();
    return end;
  });
</script>

<button
  type="button"
  class="btn btn-accent hold"
  class:holding
  {disabled}
  data-testid={testid}
  title={tr('Press and hold to confirm')}
  onpointerdown={(e) => {
    if (e.button === 0) begin();
  }}
  onpointerup={end}
  onpointerleave={end}
  onpointercancel={end}
  onkeydown={keydown}
  onkeyup={keyup}
  onblur={end}
  onclick={(e) => e.preventDefault()}
>
  <span class="fill" aria-hidden="true"></span>
  {#if glyph}<Glyph name={glyph} size={16} />{/if}
  <span class="label">{text ?? holdText(label)}</span>
</button>

<style>
  .hold {
    position: relative;
    overflow: hidden;
    isolation: isolate;
    user-select: none;
    touch-action: none;
  }

  /* The button keeps its colour under the pointer so the fill can be seen. */
  .hold:hover:not(:disabled) {
    background: var(--gm-accent);
  }

  /* How far the hold has got: a colour of its own that moves in from the left behind the words, with a keyline at its front. */
  .fill {
    position: absolute;
    inset: 0 -3px 0 0;
    z-index: -1;
    background: var(--gm-accent-held);
    border-right: 3px solid var(--gm-on-accent);
    transform: translateX(-101%);
    transition: transform var(--gm-dur-tap) var(--gm-ease-return);
  }

  .holding .fill {
    transform: none;
    transition: transform var(--gm-dur-hold) linear;
  }

  .hold:disabled .fill {
    display: none;
  }
</style>

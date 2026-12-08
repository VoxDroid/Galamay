<script lang="ts">
  // One of the project's own glyphs (design/icons/out), drawn as an inline
  // SVG path that follows `currentColor`. At 16 px the separate 16 px drawing
  // is used, as the design asks. Glyphs are decoration next to a word, so they
  // are hidden from screen readers unless given a label.
  import { GLYPHS, type GlyphName } from '../../generated/glyphs.ts';

  let {
    name,
    size = 16,
    label = null,
  }: { name: GlyphName; size?: 16 | 20 | 24; label?: string | null } = $props();

  const d = $derived(size === 16 ? GLYPHS[name].d16 : GLYPHS[name].d);
</script>

<svg
  class="glyph"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  role={label ? 'img' : undefined}
  aria-label={label ?? undefined}
  aria-hidden={label ? undefined : 'true'}
  focusable="false"
><path fill="currentColor" {d} /></svg>

<style>
  .glyph {
    flex: none;
    display: inline-block;
    vertical-align: middle;
  }
</style>

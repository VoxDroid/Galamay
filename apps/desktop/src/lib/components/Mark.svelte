<script lang="ts">
  // The app icon. The small drawing is used up to 48 device pixels and the
  // main drawing from 64, as the design asks; srcset picks by screen density.
  let { size = 32 }: { size?: 32 | 48 } = $props();
</script>

{#if size === 32}
  <img
    class="mark"
    src="/mark/galamay-32.png"
    srcset="/mark/galamay-32.png 1x, /mark/galamay-48.png 1.5x, /mark/galamay-64.png 2x"
    width="32"
    height="32"
    alt=""
  />
{:else}
  <img
    class="mark"
    src="/mark/galamay-48.png"
    srcset="/mark/galamay-48.png 1x, /mark/galamay-64.png 1.34x, /mark/galamay-128.png 2x"
    width="48"
    height="48"
    alt=""
  />
{/if}

<style>
  .mark {
    flex: none;
    display: block;
  }
</style>

<script lang="ts">
  // The app icon, from the extension's icons/ folder: the small drawing up to
  // 48 device pixels, the main drawing from 64, picked by screen density.
  // Drawn as a background so that the panel holds no image element at all:
  // any <img> in it would be something that should not be there.
  let { size = 32 }: { size?: 24 | 32 } = $props();
</script>

<span class="mark" class:s24={size === 24} aria-hidden="true"></span>

<style>
  .mark {
    flex: none;
    display: block;
    width: 32px;
    height: 32px;
    background: image-set(url('/icons/galamay-32.png') 1x, url('/icons/galamay-48.png') 1.5x, url('/icons/galamay-64.png') 2x)
      center / contain no-repeat;
  }

  .mark.s24 {
    width: 24px;
    height: 24px;
    background-image: image-set(url('/icons/galamay-32.png') 1x, url('/icons/galamay-48.png') 2x);
  }
</style>

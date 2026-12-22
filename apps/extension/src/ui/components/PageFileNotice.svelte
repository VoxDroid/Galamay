<!-- A page file the user attached may still be in the message box: what that means, and how to say it is gone. -->
<script lang="ts">
  interface Props {
    gone: () => void;
  }

  const { gone }: Props = $props();
</script>

<p class="sm" role="status" data-testid="page-file">
  A page you attached may still be in the message box, so Galamay sends nothing on this page, in whatever chat it shows: results and messages wait until
  you send your message. If you removed the file, say so.
  <button type="button" class="text-btn sm" data-testid="page-file-gone" onclick={gone}>The file is gone</button>
</p>

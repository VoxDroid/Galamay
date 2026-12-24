<script lang="ts">
  // A call of one of Galamay's own tools for the clipboard, the screen and
  // other chats, or of a connected server's tool (protocol section 3, `external`):
  // what it is and what Galamay cannot do about it, then the server, the
  // tool and the arguments Galamay will send, in full (wrapped, never cut by
  // the panel, hidden characters shown as marked escapes). What the server
  // says of its tool is shown as the server's words: a server can be wrong.
  import type { ExternalPreview } from '../../shared/protocol.ts';
  import ArgsText from './ArgsText.svelte';
  import RawText from './RawText.svelte';
  import SafeText from './SafeText.svelte';
  import { tr } from '../../generated/i18n/tr.ts';
  import Tr from '../../generated/i18n/Tr.svelte';

  let { external, tool = '' }: { external: ExternalPreview; tool?: string } = $props();

  /** Galamay's own `chat.ask`: a text for another chat, not a tool of a server. */
  const question = $derived(tool === 'chat.ask');
  /** Galamay's own tools for the clipboard and the screen, said as the app says them. */
  const OWN_WORDS: Readonly<Record<string, string>> = {
    'clipboard.read': tr('The AI asks to read your clipboard.'),
    'clipboard.write': tr('The AI asks to put text on your clipboard.'),
    'screen.capture': tr('The AI asks for a picture of your screen.'),
  };
  const own = $derived(OWN_WORDS[tool]);

  const hint = $derived(
    external.read_only
      ? tr('this tool only reads.')
      : external.destructive
        ? tr('this tool can delete or overwrite things.')
        : tr('this tool can change things, but does not delete or overwrite them.'),
  );
</script>

<div class="external" data-testid="approval-external">
  {#if question}
    <p class="sm warn" data-testid="external-warning">
      {tr("This text is typed into another chat and sent there, so it goes to that chat's site, which counts it like a message of yours. Galamay cannot take it back.")}
    </p>
    <dl class="parts sm">
      <div>
        <dt class="muted">{tr('The text to send')}</dt>
        <dd><RawText value={external.arguments} testid="external-arguments" /></dd>
      </div>
    </dl>
  {:else if own !== undefined}
    <p class="sm warn" data-testid="external-warning">{own}</p>
    {#if tool === 'clipboard.write'}
      <p class="sm muted">{tr('This replaces what is on the clipboard now. The text below is exactly what will be put there.')}</p>
      <RawText value={external.arguments} testid="external-arguments" />
      {#if !external.complete}<p class="sm strong" data-testid="external-incomplete">{tr('Not all of it is shown.')}</p>{/if}
    {/if}
  {:else}
  <p class="strong" data-testid="external-head">
    <Tr text={'Use a tool from {server}.'}>
      {#snippet server()}<SafeText value={external.server} max={24} oneLine />{/snippet}
    </Tr>
  </p>
  <p class="sm warn" data-testid="external-warning">
    {tr('This tool comes from a program Galamay does not control. Galamay cannot limit it to your folders or undo it.')}
  </p>
  <dl class="parts sm">
    <div>
      <dt class="muted">{tr('Server')}</dt>
      <dd><RawText value={external.server} testid="external-server" /></dd>
    </div>
    <div>
      <dt class="muted">{tr('Tool')}</dt>
      <dd><RawText value={external.tool} testid="external-tool" /></dd>
    </div>
    <div>
      <dt class="muted">{tr('What Galamay sends it')}</dt>
      <dd><ArgsText value={external.arguments} testid="external-arguments" /></dd>
    </div>
  </dl>
  {#if !external.complete}
    <p class="sm" data-testid="external-incomplete">{tr('Not all of it is shown: the arguments are longer than this, and the tool gets them whole.')}</p>
  {/if}
  <p class="sm" data-testid="external-hint"><span class="muted">{tr("The server's words, not Galamay's:")}</span>{` ${hint}`}</p>
  {/if}
</div>

<style>
  .external {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .warn {
    font-weight: var(--gm-weight-strong);
  }

  .parts {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
    min-width: 0;
  }

  .parts dd {
    margin: var(--gm-space-1) 0 0;
    min-width: 0;
  }

  /* Shown in full: never in a box that scrolls out of sight. */
  .external :global(.raw-text) {
    max-height: none;
    overflow: visible;
    padding: var(--gm-space-1) var(--gm-space-2);
  }
</style>

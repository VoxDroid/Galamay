<script lang="ts">
  // Which chat a task, an approval, a process or a task list belongs to: the
  // site as a small label, then the chat's title. The title comes from a web
  // page, so it is a text node only, hidden characters are shown as escapes,
  // and a long one is cut; the tooltip holds all of it. Without a site and a
  // title it reads as the chat's id and tab.
  import { CHAT_TITLE_SHOWN, chatWords } from '../chat.ts';
  import type { ChatLabel } from '../types.ts';

  let {
    chat,
    tab = null,
    id = '',
    max = CHAT_TITLE_SHOWN,
    testid = 'chat-name',
  }: { chat: ChatLabel | null | undefined; tab?: number | null; id?: string; max?: number; testid?: string } = $props();

  const words = $derived(chatWords(chat, tab, id, max));
  // Kept as a value: written in the markup, the space after the colon would be trimmed away.
  const SEP = ': ';
</script>

<span class="chat-name untrusted" data-testid={testid} data-cut={words.cut} title={words.full}
  >{#if words.site}<span class="site" data-testid="chat-site">{words.site}</span>{/if}{#if words.site && words.title}<span class="sep">{SEP}</span>{/if}{#if words.title}<span class="title" data-testid="chat-title">{words.title}</span>{/if}{#if words.fallback}<span
      class="fallback"
      data-testid="chat-fallback">{words.fallback}</span
    >{/if}</span
>

<style>
  .chat-name {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .site {
    font-size: var(--gm-size-xs);
    line-height: var(--gm-leading-xs);
    font-weight: var(--gm-weight-strong);
    letter-spacing: 0.04em;
    color: var(--gm-text-muted);
  }

  .sep {
    color: var(--gm-text-muted);
  }

  .fallback {
    color: var(--gm-text-muted);
  }
</style>

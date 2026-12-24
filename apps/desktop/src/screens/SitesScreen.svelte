<script lang="ts">
  // Sites: the chat sites the extension supports, which of them have a chat
  // open and connected now, how each chat is doing in the words the page's
  // chip uses, the newest site check, and "Open", which starts a new chat in
  // the user's default browser. The list comes from the extension; this app
  // keeps no copy. Open sends only the site's id: the address is looked up
  // and checked on the other side, and only an https address of that site
  // is ever opened. Nothing here signs in or picks a model.
  //
  // A chat's title comes from a web page and is shown as text only.
  import type { AppState } from '../lib/state.svelte.ts';
  import ChatName from '../lib/components/ChatName.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import SiteCheck from '../lib/components/SiteCheck.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { CHAT_STATE_WORDS, SITES_WORDS, SITE_MODE_WORDS, TAB_HIDDEN_WORDS, whenMs } from '../lib/text.ts';
  import { onMount } from 'svelte';
  import { say } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  onMount(() => {
    void app.loadSites();
  });

  const view = $derived(app.sites);
  const connected = $derived(app.status?.connected === true);
  let error = $state<string | null>(null);

  /** The chats of a site that the extension reports on its session now. */
  function chatsOf(known: NonNullable<typeof view>, id: string): NonNullable<typeof view>['chats'] {
    return known.chats.filter((c) => c.present && c.chat.site === id);
  }

  async function open(id: string): Promise<void> {
    error = null;
    const r = await app.openSite(id);
    if (!r.ok && r.error.code !== 'busy') error = r.error.message;
  }
</script>

<section aria-labelledby="sites-title" class="screen">
  <h1 id="sites-title" class="display d2">{SITES_WORDS.title}</h1>
  <p class="lg explain">{SITES_WORDS.lead}</p>

  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="sites-error" />{/if}

  {#if !connected || view === null || view.sites.length === 0}
    <div class="none" data-testid="sites-none">
      <p class="strong">{SITES_WORDS.noExtension}</p>
      <p class="muted">{SITES_WORDS.noExtensionDetail}</p>
    </div>
  {:else}
    <ul class="list" data-testid="site-list">
      {#each view.sites as site (site.id)}
        {@const chats = chatsOf(view, site.id)}
        <li class="card site" data-testid="site-row" data-site={site.id} data-open={chats.length > 0}>
          <div class="head">
            <span class="strong" data-testid="site-name"><SafeText value={site.name} max={64} oneLine /></span>
            <button
              type="button"
              class="btn btn-outline"
              data-testid="site-open"
              aria-label={SITES_WORDS.openLabel(site.name)}
              disabled={app.busy.has(`open-site:${site.id}`)}
              onclick={() => void open(site.id)}>{SITES_WORDS.open}</button
            >
          </div>
          {#if chats.length === 0}
            <p class="sm muted" data-testid="site-no-chat">{SITES_WORDS.noChat}</p>
          {:else}
            <ul class="chats">
              {#each chats as c (c.tab)}
                {@const words = CHAT_STATE_WORDS[c.state]}
                {@const report = app.probes[c.tab]}
                <li class="chat" data-testid="site-chat" data-tab={c.tab} data-state={c.state}>
                  <p class="sm">
                    <ChatName chat={c.chat} tab={c.tab} testid="site-chat-name" />
                    {#if c.mode}<span class="muted" data-testid="site-chat-mode">{SITE_MODE_WORDS[c.mode]}</span>{/if}
                  </p>
                  <p class="sm" data-testid="site-chat-state">
                    <span class="strong">{words.word}</span>{#if words.needs}<span class="muted">{`: ${words.needs}`}</span>{/if}
                  </p>
                  {#if c.hidden}<p class="sm muted" data-testid="site-chat-hidden">{TAB_HIDDEN_WORDS}</p>{/if}
                  <p class="xs muted" data-testid="site-chat-check">
                    {#if report}{SITES_WORDS.lastCheck(report.ok, whenMs(report.at_ms))}{:else}{SITES_WORDS.noCheck}{/if}
                  </p>
                  <SiteCheck {app} tab={c.tab} place="detail" />
                </li>
              {/each}
            </ul>
          {/if}
        </li>
      {/each}
    </ul>
    <p class="xs muted">{SITES_WORDS.opens}</p>
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .explain {
    max-width: 760px;
  }

  .none {
    display: grid;
    gap: var(--gm-space-2);
    max-width: 760px;
  }

  .list,
  .chats {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .site {
    display: grid;
    gap: var(--gm-space-3);
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--gm-space-4);
  }

  .chat {
    display: grid;
    gap: var(--gm-space-1);
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
    min-width: 0;
  }
</style>

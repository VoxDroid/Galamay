<script lang="ts">
  // "Attach a page": the user picks open tabs, their text goes into the chat's
  // message box as a file, and the user sends it. The permissions are asked
  // for at the two clicks and given back (src/ui/lib/attach-page.ts).
  import { onDestroy } from 'svelte';
  import { PAGES_MAX, type TabChoice } from '../../shared/attach-page.ts';
  import { attachChosen, browserPages, giveBack, openTabList, type PageApi, type TabList } from '../lib/attach-page.ts';
  import SafeText from './SafeText.svelte';

  let {
    site,
    blocked,
    send,
    holding,
    api = browserPages,
  }: {
    site: string;
    /** Why nothing can be attached here: the site has no way, or the app has attachments off. */
    blocked: 'no_way' | 'off' | null;
    /** Puts the file into the chat's message box; null when it is there, else why not. */
    send: (name: string, text: string) => Promise<string | null>;
    /** Tells the background which site access is held, in case the panel closes before giving it back. */
    holding: (origins: string[]) => void;
    api?: PageApi;
  } = $props();

  let list = $state<TabList | null>(null);
  let picked = $state<number[]>([]);
  let busy = $state(false);
  let said = $state<string | null>(null);
  let gone = false;

  const whyNot = $derived(
    blocked === 'no_way'
      ? `${site} has no way to attach a file, so a page cannot be attached here.`
      : blocked === 'off'
        ? 'Attaching files is turned off in the Galamay app (Settings), so a page cannot be attached.'
        : null,
  );

  function close(): void {
    if (list === null) return;
    list = null;
    picked = [];
    void giveBack(api);
  }

  function start(): void {
    said = null;
    if (whyNot !== null) {
      said = whyNot;
      return;
    }
    busy = true;
    // Nothing is awaited before this call: the browser takes the question only from the click.
    void openTabList(api).then((r) => {
      busy = false;
      if (gone) void giveBack(api);
      else if ('error' in r) said = r.error;
      else list = r;
    });
  }

  function choose(id: number, on: boolean): void {
    picked = on ? [...picked, id].slice(0, PAGES_MAX) : picked.filter((x) => x !== id);
  }

  function attach(): void {
    const from = list;
    if (from === null || picked.length === 0) return;
    const chosen = from.choices.filter((c: TabChoice) => picked.includes(c.id));
    busy = true;
    said = null;
    // As above: asked from the click.
    void attachChosen(api, from, chosen, holding).then(async (r) => {
      list = null;
      picked = [];
      if (!('error' in r) && !gone) {
        const why = await send(r.name, r.text);
        const cut = r.cut === 0 ? '' : ' A long page was cut.';
        said = why ?? `Attached ${r.name}. It goes to ${site} when you send your message.${cut}`;
      } else if ('error' in r) said = r.error;
      busy = false;
    });
  }

  onDestroy(() => {
    gone = true;
    close();
  });
</script>

<svelte:window onpagehide={close} />

<div class="attach">
  {#if list === null}
    <button type="button" class="btn btn-outline" data-testid="attach-page" disabled={busy} onclick={start}>Attach a page</button>
    {#if busy}<p class="sm muted" role="status">Working.</p>{/if}
  {:else}
    <fieldset disabled={busy}>
      <legend class="sm strong">Attach a page</legend>
      {#if list.choices.length === 0}
        <p class="sm muted" data-testid="attach-none">No other web page is open in this window.</p>
      {:else}
        <p class="sm muted">Choose up to {PAGES_MAX}. Their visible text goes into the message box as a file, as it is. Nothing is sent.</p>
        <ul>
          {#each list.choices as c (c.id)}
            <li>
              <label class="sm">
                <input
                  type="checkbox"
                  data-testid="attach-tab"
                  checked={picked.includes(c.id)}
                  disabled={!picked.includes(c.id) && picked.length >= PAGES_MAX}
                  onchange={(e) => choose(c.id, e.currentTarget.checked)}
                />
                <span class="what">
                  <SafeText value={c.title} max={120} oneLine />
                  <span class="muted"><SafeText value={c.host} max={80} oneLine /></span>
                </span>
              </label>
            </li>
          {/each}
        </ul>
      {/if}
      <div class="buttons">
        {#if list.choices.length > 0}
          <button type="button" class="btn btn-ink" data-testid="attach-chosen" disabled={picked.length === 0} onclick={attach}>Attach to chat</button>
        {/if}
        <button type="button" class="text-btn sm" data-testid="attach-cancel" onclick={close}>Cancel</button>
      </div>
    </fieldset>
  {/if}
  {#if said !== null}<p class="sm" role="status" data-testid="attach-said">{said}</p>{/if}
</div>

<style>
  .attach {
    display: grid;
    gap: var(--gm-space-2);
    justify-items: start;
  }

  fieldset {
    display: grid;
    gap: var(--gm-space-3);
    width: 100%;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  ul {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 320px;
    overflow-y: auto;
  }

  label {
    display: flex;
    align-items: baseline;
    gap: var(--gm-space-3);
    min-height: var(--gm-hit-min);
    cursor: pointer;
  }

  .what {
    display: grid;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }
</style>

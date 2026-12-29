<script lang="ts">
  // "Attach a page": the user picks open tabs, their text goes into the chat's
  // message box as a file, and the user sends it. The permissions are asked
  // for at the two clicks and given back (src/ui/lib/attach-page.ts). The
  // button is the user's own: it works whether or not the AI may attach files.
  import { onDestroy, onMount } from 'svelte';
  import { PAGES_MAX, type TabChoice } from '../../shared/attach-page.ts';
  import { userHeld, type Access } from '../../shared/page-access.ts';
  import { attachChosen, browserPages, closeTabList, openTabList, type Claim, type PageApi, type TabList } from '../lib/attach-page.ts';
  import SafeText from './SafeText.svelte';
  import { say, tr } from '../../generated/i18n/tr.ts';

  let {
    site,
    noWay,
    send,
    claim,
    api = browserPages,
    quiet = false,
  }: {
    site: string;
    /** The site takes no files. */
    noWay: boolean;
    /** Puts the file into the chat's message box; null when it is there, else why not. */
    send: (name: string, text: string) => Promise<string | null>;
    /** Tells the background what this panel has open, so it gives it back if the panel closes. */
    claim: Claim;
    api?: PageApi;
    /** Drawn as a link, in a line of links. */
    quiet?: boolean;
  } = $props();

  // Raw: these go to the browser's storage as they are, which takes no wrapped objects.
  let list = $state.raw<TabList | null>(null);
  let picked = $state<number[]>([]);
  let busy = $state(false);
  let said = $state<string | null>(null);
  /** What the user themself has allowed, kept up to date: a click cannot wait for it. */
  let held = $state.raw<Access | null>(null);
  let gone = false;
  let reading = false;
  let unwatch: (() => void) | null = null;

  function look(): void {
    void userHeld(api.access).then(
      (h) => (held = h),
      () => undefined,
    );
  }

  onMount(() => {
    look();
    unwatch = api.watch(look);
  });

  function close(): void {
    // While pages are read, `attachChosen` gives everything back itself when it is done.
    if (list === null || reading) return;
    const { id } = list;
    list = null;
    picked = [];
    void closeTabList(api, id, claim);
  }

  function start(): void {
    said = null;
    if (noWay) {
      said = tr('{site} has no way to attach a file, so a page cannot be attached here.', { site });
      return;
    }
    if (held === null) return;
    busy = true;
    // Nothing is awaited before this call: the browser takes the question only from the click.
    void openTabList(api, held, claim).then((r) => {
      busy = false;
      if ('error' in r) said = r.error;
      else if (gone) void closeTabList(api, r.id, claim);
      else list = r;
    });
  }

  function choose(id: number, on: boolean): void {
    picked = on ? [...picked, id].slice(0, PAGES_MAX) : picked.filter((x) => x !== id);
  }

  function attach(): void {
    const ready = list !== null && held !== null ? { from: list, before: held } : null;
    if (ready === null || picked.length === 0) return;
    const { from, before } = ready;
    const chosen = from.choices.filter((c: TabChoice) => picked.includes(c.id));
    busy = true;
    reading = true;
    said = null;
    // As above: asked from the click.
    void attachChosen(api, from, chosen, before, claim).then(async (r) => {
      reading = false;
      list = null;
      picked = [];
      if ('error' in r) said = r.error;
      else if (!gone) {
        const why = await send(r.name, r.text);
        const done =
          r.cut === 0
            ? tr('Attached {name}. It goes to {site} when you send your message.', { name: r.name, site })
            : tr('Attached {name}. It goes to {site} when you send your message. A long page was cut.', { name: r.name, site });
        said = why === null ? done : say(why);
      }
      busy = false;
    });
  }

  onDestroy(() => {
    gone = true;
    unwatch?.();
    close();
  });
</script>

<svelte:window onpagehide={close} />

<div class="attach">
  {#if list === null}
    <button type="button" class={quiet ? 'text-btn sm' : 'btn btn-outline'} data-testid="attach-page" disabled={busy || held === null} onclick={start}>{tr('Attach a page')}</button>
    {#if busy}<p class="sm muted" role="status">{tr('Working.')}</p>{/if}
  {:else}
    <fieldset disabled={busy}>
      <legend class="sm strong">{tr('Attach a page')}</legend>
      {#if list.choices.length === 0}
        <p class="sm muted" data-testid="attach-none">{tr('No other web page is open in this window. Pages of private windows are never offered.')}</p>
      {:else}
        <p class="sm muted">{tr('Choose up to {PAGES_MAX}. Their text, as far as Galamay can tell it is visible, goes into the message box as a file. It is not masked, and nothing is sent.', { PAGES_MAX })}</p>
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
                  <span class="muted"><SafeText value={c.address} max={120} oneLine /></span>
                </span>
              </label>
            </li>
          {/each}
        </ul>
      {/if}
      <div class="buttons">
        {#if list.choices.length > 0}
          <button type="button" class="btn btn-ink" data-testid="attach-chosen" disabled={picked.length === 0} onclick={attach}>{tr('Attach to chat')}</button>
        {/if}
        <button type="button" class="text-btn sm" data-testid="attach-cancel" onclick={close}>{tr('Cancel')}</button>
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

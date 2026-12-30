<script lang="ts">
  // No chat page in the tab: one line, and a new chat on up to four sites,
  // the rest behind "All sites".
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    sites,
    onopen,
  }: {
    /** The supported sites with the address of a new chat on each, in their order. */
    sites: ReadonlyArray<{ id: string; name: string; url?: string }>;
    onopen: (url: string) => void;
  } = $props();

  const open = $derived(sites.flatMap((s) => (s.url === undefined ? [] : [{ id: s.id, name: s.name, url: s.url }])));
  const first = $derived(open.slice(0, 4));
  const rest = $derived(open.slice(4));
</script>

{#snippet button(s: { id: string; name: string; url: string })}
  <button type="button" class="btn btn-outline" data-testid="open-site" data-site={s.id} onclick={() => onopen(s.url)}>{s.name}</button>
{/snippet}

<div class="none" data-testid="not-a-chat">
  <p>{tr('Open a chat page to use Galamay here.')}</p>
  {#if first.length > 0}
    <div class="sites">
      {#each first as s (s.id)}{@render button(s)}{/each}
    </div>
  {/if}
  {#if rest.length > 0}
    <details data-testid="all-sites">
      <summary class="sm">{tr('All sites')}</summary>
      <div class="sites">
        {#each rest as s (s.id)}{@render button(s)}{/each}
      </div>
    </details>
  {/if}
</div>

<style>
  .none {
    display: grid;
    gap: var(--gm-space-3);
  }

  .sites {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2);
  }

  summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  details > .sites {
    padding-top: var(--gm-space-2);
  }
</style>

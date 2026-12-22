<script lang="ts">
  // The files and folders the AI watches for changes (fs.watch). Each is
  // listed with its chat and how long it has left; Stop ends it at once.
  // The list is read again every few seconds while it is on screen.
  import type { AppState } from '../state.svelte.ts';
  import type { WatchInfo } from '../types.ts';
  import ChatName from './ChatName.svelte';
  import PathText from './PathText.svelte';
  import { duration } from '../text.ts';
  import { onMount } from 'svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  onMount(() => {
    app.invalidate('watches');
    const id = setInterval(() => app.invalidate('watches'), 5000);
    return () => clearInterval(id);
  });

  async function stop(w: WatchInfo): Promise<void> {
    const r = await app.stopWatch(w.id);
    error = r.ok ? null : r.error.message;
  }
</script>

{#if app.watches.length > 0}
  <section class="watches" aria-labelledby="watches-title" data-testid="watch-list">
    <h2 id="watches-title" class="display d1">{tr('Watched files and folders')}</h2>
    <p class="sm muted">
      {tr('The AI asked to be told when these change. Each ends by itself when the AI stops reading it. Galamay only looks; it changes nothing.')}
    </p>
    {#if error}<p class="sm" role="alert" data-testid="watch-error">{error}</p>{/if}
    <ul class="list">
      {#each app.watches as w (w.id)}
        <li class="card watch" data-testid="watch-row">
          <div class="info">
            <PathText value={w.path} />
            <span class="sm meta">
              <span>{w.recursive ? tr('with everything below it') : tr('this level only')}</span>
              <span>{trn(w.entries, '{n} entry', '{n} entries')}</span>
              <span>{tr('{waiting} waiting to be read', { waiting: w.waiting })}</span>
              <span class="faint">{tr('ends by itself in {time} without a read', { time: duration(w.ends_in_secs * 1000) })}</span>
              <ChatName chat={w.chat} tab={null} id={w.chat.chat} testid="watch-chat" />
            </span>
          </div>
          <button type="button" class="btn btn-outline" data-testid="watch-stop" disabled={app.busy.has(`watch:${w.id}`)} onclick={() => void stop(w)}>{tr('Stop')}</button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .watches {
    display: grid;
    gap: var(--gm-space-3);
  }

  .list {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .watch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-3);
  }

  .info {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2) var(--gm-space-4);
  }
</style>

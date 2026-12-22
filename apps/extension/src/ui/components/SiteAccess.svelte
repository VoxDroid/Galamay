<script lang="ts">
  // Firefox only: the chat sites the browser has not allowed Galamay to use,
  // and the one button that asks for them. Shows nothing where nothing is
  // missing (always so in Chrome). The browser takes the question only from
  // a click, so the button is the only way it is asked.
  import { onMount } from 'svelte';
  import { browserApi } from '../../shared/browser.ts';
  import { siteName, watchSiteAccess, type SiteAccessState } from '../lib/site-access.ts';
  import Alert from './Alert.svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let { initial = { missing: [], answer: 'none' } }: { initial?: SiteAccessState } = $props();

  // svelte-ignore state_referenced_locally
  let access = $state.raw<SiteAccessState>(initial);
  let watch: ReturnType<typeof watchSiteAccess> | null = null;

  onMount(() => {
    watch = watchSiteAccess(browserApi, (s) => (access = s));
    return () => watch?.stop();
  });

  const names = $derived(access.missing.map(siteName).join(', '));
</script>

{#if access.missing.length > 0}
  <section class="access" data-testid="site-access">
    <p class="sm"><span class="strong">{tr('Galamay is not allowed on the chat sites yet.')}</span></p>
    <p class="sm muted" data-testid="site-access-sites">
      {tr('Firefox lets you choose which sites an add-on may use. Until you allow them, Galamay does nothing on: {names}.', { names })}
    </p>
    <button type="button" class="btn btn-accent" data-testid="site-access-allow" onclick={() => watch?.allow()}>{tr('Allow the chat sites')}</button>
    {#if access.answer === 'refused'}
      <Alert
        kind="note"
        text={tr("Not allowed. Galamay does nothing on these sites until you allow them here, or in the Permissions of Galamay on the browser's add-ons page.")}
        testid="site-access-refused"
      />
    {/if}
  </section>
{:else if access.answer === 'granted'}
  <p class="sm" data-testid="site-access-granted">{tr('Allowed. Reload the chat page for Galamay to start there.')}</p>
{/if}

<style>
  .access {
    display: grid;
    gap: var(--gm-space-3);
    justify-items: start;
    padding: var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-md);
  }
</style>

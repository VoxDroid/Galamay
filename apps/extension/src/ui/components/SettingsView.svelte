<script lang="ts">
  // What is set once, in place of the panel's content until Back: how Galamay
  // works in this browser, the chat shown, the saved prompts, and the ways to
  // Pairing, Help and About.
  import type { Snippet } from 'svelte';
  import { tr } from '../../generated/i18n/tr.ts';

  let {
    onback,
    onpair,
    onhelp,
    onabout,
    children,
  }: {
    onback: () => void;
    onpair: () => void;
    onhelp: () => void;
    onabout: () => void;
    children?: Snippet | undefined;
  } = $props();

  /** The view replaced what had the focus: it goes to the way back. */
  function focus(el: HTMLButtonElement): void {
    el.focus();
  }
</script>

<section class="settings" data-testid="settings" aria-labelledby="settings-title">
  <p><button type="button" class="text-btn sm" data-testid="settings-back" use:focus onclick={onback}>{tr('Back')}</button></p>
  <h2 id="settings-title" class="display d3">{tr('Settings')}</h2>
  {@render children?.()}
  <hr class="hair" />
  <div class="links">
    <button type="button" class="text-btn sm" data-testid="open-pairing" onclick={onpair}>{tr('Pairing')}</button>
    <button type="button" class="text-btn sm" data-testid="open-help" onclick={onhelp}>{tr('Help')}</button>
    <button type="button" class="text-btn sm" data-testid="open-about" onclick={onabout}>{tr('About')}</button>
  </div>
</section>

<style>
  .settings {
    display: grid;
    gap: var(--gm-space-4);
    min-width: 0;
  }

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-4);
  }
</style>

<script lang="ts">
  // The user's saved prompts, kept in the Galamay app. The button puts one
  // into the chat's message box; it is never sent from here.
  import type { PromptView } from '../../shared/internal.ts';
  import SafeText from './SafeText.svelte';
  import { tr } from '../../generated/i18n/tr.ts';
  import Tr from '../../generated/i18n/Tr.svelte';

  let { prompts, oninsert }: { prompts: PromptView[]; oninsert: (name: string) => void } = $props();
</script>

<details class="prompts" data-testid="prompts">
  <summary class="sm">{tr('Your prompts ({length})', { length: prompts.length })}</summary>
  <div class="body">
    <p class="sm muted">
      <Tr text={'Put one into the message box, or start your message with its name, like {name}. You change them in the Galamay app, under Settings, Skills.'}>
        {#snippet name()}{#each prompts.slice(0, 1) as first (first.name)}<span class="mono">{`/${first.name}`}</span>{/each}{/snippet}
      </Tr>
    </p>
    <ul>
      {#each prompts as p (p.name)}
        <li data-testid="prompt" data-name={p.name}>
          <span class="what sm">
            <span class="mono name">{`/${p.name}`}</span>
            <span class="muted"><SafeText value={p.line} max={120} oneLine /></span>
          </span>
          <button type="button" class="btn btn-outline" data-testid="prompt-insert" aria-label={tr('Put {name} into the message box', { name: p.name })} onclick={() => oninsert(p.name)}>{tr('Insert')}</button>
        </li>
      {/each}
    </ul>
  </div>
</details>

<style>
  .prompts > summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .body {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-2) 0 var(--gm-space-3);
  }

  ul {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 320px;
    overflow-y: auto;
  }

  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .what {
    display: grid;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .name {
    font-weight: 600;
  }

  li button {
    flex: none;
  }
</style>

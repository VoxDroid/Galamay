<script lang="ts">
  // What one chat was given at its start from the user's instruction files
  // and skills. Read only. File paths are shown as paths; nothing of a
  // file's text is shown here.
  import PathText from './PathText.svelte';
  import SafeText from './SafeText.svelte';
  import { INSTRUCTION_WORDS } from '../text.ts';
  import { say, trn } from '../../generated/i18n/tr.ts';
  import type { ChatInstructions } from '../types.ts';

  let { use }: { use: ChatInstructions } = $props();
</script>

<div class="uses" data-testid="instruction-use">
  <p class="sm strong">{INSTRUCTION_WORDS.useTitle}</p>
  {#if use.files.length > 0}
    <ul class="files">
      {#each use.files as f (f.path + String(f.user_wide))}
        <li class="sm" data-testid="instruction-use-file">
          {#if f.user_wide}<span class="muted">{INSTRUCTION_WORDS.userWide}</span>{/if}
          <PathText value={f.path} />
          <span class="muted">{`${trn(f.chars, '{n} character', '{n} characters')}${f.cut ? INSTRUCTION_WORDS.cut : ''}${f.masked > 0 ? INSTRUCTION_WORDS.masked(f.masked) : ''}`}</span>
        </li>
      {/each}
    </ul>
  {/if}
  {#each use.skipped as s, i (i)}
    <p class="sm muted" data-testid="instruction-use-skipped"><SafeText value={say(s)} max={300} oneLine /></p>
  {/each}
  {#if use.skills > 0}
    <p class="sm" data-testid="instruction-use-skills">{INSTRUCTION_WORDS.skillsListed(use.skills)}</p>
  {/if}
</div>

<style>
  .uses {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .files {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .files li {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
    min-width: 0;
  }
</style>

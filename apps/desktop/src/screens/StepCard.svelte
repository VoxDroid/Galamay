<script lang="ts">
  // One journal step of a task: what was changed, its state, and undo for
  // this step alone.
  import type { JournalEntry } from '../lib/types.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import Chip from '../lib/components/Chip.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import { refocus } from '../lib/focus.ts';
  import { allowedByText } from '../lib/modes.ts';
  import { STEP_LOOK, commandClassLook, isCommand, nativePathsIn, reversibleStep, toolInfo, visibleProse, when } from '../lib/text.ts';
  import { say, tr } from '../generated/i18n/tr.ts';

  let {
    entry,
    cardPaths = [],
    busy,
    onundo,
  }: {
    entry: JournalEntry;
    /** The paths of the step's card, as its approval preview showed them. */
    cardPaths?: readonly string[];
    busy: boolean;
    onundo: (step: number) => void;
  } = $props();

  const tool = $derived(toolInfo(entry.tool));
  const look = $derived(STEP_LOOK[entry.status]);
  // Every form in which the step's text may name its paths.
  const named = $derived([...entry.paths, ...cardPaths]);
  // What a connected server answered stays as it wrote it: translated, it would read as Galamay's own words.
  const noteShown = (text: string): string => nativePathsIn(entry.tool.startsWith('mcp.') ? text : say(text), named);
  const allowed = $derived(allowedByText(entry.allowed_by));
  const classLook = $derived(isCommand(entry.tool) ? commandClassLook(entry.class) : null);
  let asking = $state(false);
  let undoButton = $state<HTMLButtonElement | null>(null);
</script>

<li class="card step reach" data-palette={look.palette} data-testid="step" data-step={entry.step} data-status={entry.status}>
  <header class="head">
    <span class="muted glyph"><Glyph name={tool.glyph} size={16} /></span>
    <span class="strong sm">{tool.words}</span>
    <span class="faint xs">{tr('step {step}', { step: String(entry.step) })}</span>
    <span class="spacer"></span>
    {#if !reversibleStep(entry)}
      <span class="sm strong" data-testid="step-no-undo">{tr('Cannot be undone')}</span>
    {:else if entry.status === 'done' && !asking}
      <button type="button" class="text-btn sm" data-testid="undo-step" bind:this={undoButton} disabled={busy} onclick={() => (asking = true)}
        ><Glyph name="undo" size={16} /> {tr('Undo this step')}</button
      >
    {/if}
    {#if classLook}<span data-testid="step-class" data-class={entry.class}><Chip look={classLook} /></span>{/if}
    <Chip {look} />
  </header>
  <p class="summary"><SafeText value={nativePathsIn(say(entry.summary), named)} max={300} /></p>
  {#if entry.paths.length > 0}
    <ul class="paths">
      {#each entry.paths as p, i (i)}
        <li><PathText value={p} copy={tr('Copy the path')} copyTestid="step-path-copy" /></li>
      {/each}
    </ul>
  {/if}
  {#if entry.note}
    {@const note = noteShown(entry.note)}
    <p class="sm muted note">
      <SafeText value={note} max={500} />
      <CopyButton text={visibleProse(note)} what={tr('Copy this note')} testid="step-note-copy" />
    </p>
  {/if}
  <p class="faint xs">
    {when(entry.created_at)}{#if allowed}<span data-testid="step-allowed-by">{`. ${allowed}.`}</span>{/if}
  </p>
  {#if asking}
    <Confirm
      question={tr('Undo this step?')}
      confirmLabel={tr('Undo this step')}
      cancelLabel={tr('Keep the changes')}
      changesFiles
      {busy}
      testid="undo-step-confirm"
      onconfirm={() => {
        asking = false;
        onundo(entry.step);
      }}
      oncancel={() => {
        asking = false;
        refocus(() => undoButton);
      }}
    >
      {tr('Galamay puts the files back as they were before this step, if nobody changed them since. If the task is still running, it is stopped first.')}
    </Confirm>
  {/if}
</li>

<style>
  .step {
    display: grid;
    gap: var(--gm-space-2);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    flex-wrap: wrap;
  }

  .glyph {
    display: inline-flex;
  }

  .spacer {
    flex: 1;
  }

  .summary {
    min-width: 0;
  }

  .paths {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-1);
  }

  .note {
    min-width: 0;
  }
</style>

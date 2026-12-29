<script lang="ts">
  // The command a call runs, or the text it types into a running one: the
  // exact line once, in full, then where it runs and how risky it is. The
  // program, each argument as the AI gave it and how long Galamay waits are
  // folded. Nothing is shortened. All of it is plain text.
  import type { CommandPreview } from '../types.ts';
  import SafeText from './SafeText.svelte';
  import PathText from './PathText.svelte';
  import CopyButton from './CopyButton.svelte';
  import Chip from './Chip.svelte';
  import { commandClassLook, visibleProse } from '../text.ts';
  import Tr from '../../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../../generated/i18n/tr.ts';

  /** `warning`: what every command can do, said above the folded details. */
  let { command, folder, warning }: { command: CommandPreview; folder: string | null; warning?: string } = $props();

  const classLook = $derived(commandClassLook(command.class));

  // Digits are written without grouping, as before.
  function secs(n: number): string {
    if (n < 120) return trn(n, '{n} seconds', '{n} seconds', { n: String(n) });
    const m = Math.floor(n / 60);
    const s = n % 60;
    const minutes = trn(m, '{n} minute', '{n} minutes', { n: String(m) });
    return s === 0 ? minutes : trn(s, '{minutes} {n} seconds', '{minutes} {n} seconds', { minutes, n: String(s) });
  }

  // Line breaks in typed text are kept, so the rest can be out of sight: the count says it is there.
  const lines = $derived(command.line.split('\n').length);

  /** Where and for how long it runs. */
  const how = $derived.by(() => {
    if (command.background) {
      return command.limit_secs !== undefined
        ? tr('In the background. Stopped after {time} at the latest.', { time: secs(command.limit_secs) })
        : tr('In the background. No time limit.');
    }
    return command.at_limit === 'background'
      ? tr('Galamay waits up to {time} for it; if it still runs then, it goes on in the background.', { time: secs(command.wait_secs) })
      : tr('Galamay waits up to {time} for it; if it still runs then, it is stopped.', { time: secs(command.wait_secs) });
  });
</script>

<div class="command" data-testid="command-preview">
  {#if command.input}
    {@const into = command.input}
    <p class="sm strong">
      <Tr text={'Typed into process {name}, which already runs'}>{#snippet name()}<span data-testid="command-input"><SafeText value={into} max={64} /></span>{/snippet}</Tr>
    </p>
    {#if lines > 1}<p class="sm strong">{trn(lines, 'Text, {n} line', 'Text, {n} lines', { n: String(lines) })}</p>{/if}
  {/if}
  <div class="line">
    <code class="mono" data-testid="command-line"><SafeText value={command.line} max={9000} /></code>
    <CopyButton text={visibleProse(command.line)} what={tr('Copy the line')} testid="command-line-copy" />
  </div>
  {#if folder}
    <p class="sm where" data-testid="command-folder"><span class="muted">{tr('Folder')}</span> <PathText value={folder} copy={tr('Copy the path')} /></p>
  {/if}
  {#if command.terminal}
    <p class="sm where" data-testid="command-terminal"><span class="muted">{tr('Terminal')}</span> <SafeText value={command.terminal} max={64} /></p>
  {/if}
  {#if classLook}
    <p class="sm risk" data-testid="command-class" data-class={command.class}>
      <Chip look={classLook} />
      {#if command.class_why}<span data-testid="command-class-why"><SafeText value={say(command.class_why)} max={200} /></span>{/if}
    </p>
  {/if}
  {#if command.background && !command.input}
    <p class="sm strong" data-testid="command-how">{how}</p>
  {/if}
  {#if warning}
    <p class="sm strong" data-testid="command-warning">{warning}</p>
  {/if}
  {#if !command.input}
    <details class="more sm" data-testid="command-details">
      <summary>{tr('Details')}</summary>
      <dl>
        <div>
          <dt class="muted">{tr('Program')}</dt>
          <dd data-testid="command-program"><PathText value={command.program} copy={tr('Copy the program')} /></dd>
        </div>
        <div>
          <dt class="muted">{tr('Arguments')}</dt>
          <dd>
            {#if command.args.length === 0}
              <span class="muted">{tr('None')}</span>
            {:else}
              <ol class="args mono" data-testid="command-args">
                {#each command.args as a, i (i)}
                  <li><SafeText value={a} max={9000} /></li>
                {/each}
              </ol>
            {/if}
          </dd>
        </div>
        {#if !command.background}
          <div>
            <dt class="muted">{tr('How it runs')}</dt>
            <dd data-testid="command-how">{how}</dd>
          </div>
        {/if}
      </dl>
    </details>
  {/if}
</div>

<style>
  .command {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
  }

  code {
    flex: 1 1 20ch;
    min-width: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .where,
  .risk {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
    min-width: 0;
  }

  .risk {
    align-items: center;
  }

  summary {
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  dl {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
  }

  dl > div {
    display: grid;
    /* The same columns as the facts of the card (ApprovalCall). */
    grid-template-columns: 150px minmax(0, 1fr);
    gap: var(--gm-space-4);
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .args {
    margin: 0;
    /* Room for the numbers, so that they start where the other values do. */
    padding-left: 4ch;
  }
</style>

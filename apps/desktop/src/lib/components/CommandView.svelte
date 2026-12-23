<script lang="ts">
  // The command a call runs, or the text it types into a running one, in
  // full: what Galamay will start,
  // every argument as the AI gave it, and the exact line Windows passes to
  // the program. Nothing is shortened. All of it is plain text.
  import type { CommandPreview } from '../types.ts';
  import SafeText from './SafeText.svelte';
  import PathText from './PathText.svelte';
  import CopyButton from './CopyButton.svelte';
  import Chip from './Chip.svelte';
  import { commandClassLook, visibleProse } from '../text.ts';
  import { say, tr, trn } from '../../generated/i18n/tr.ts';

  let { command, folder }: { command: CommandPreview; folder: string | null } = $props();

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
</script>

<dl class="command sm" data-testid="command-preview">
  {#if classLook}
    <div>
      <dt class="muted">{tr('Risk')}</dt>
      <dd class="risk" data-testid="command-class" data-class={command.class}>
        <Chip look={classLook} />
        {#if command.class_why}<span data-testid="command-class-why"><SafeText value={say(command.class_why)} max={200} /></span>{/if}
      </dd>
    </div>
  {/if}
  <div>
    <dt class="muted">{tr('Program')}</dt>
    <dd data-testid="command-program"><PathText value={command.program} copy={tr('Copy the program')} /></dd>
  </div>
  {#if command.terminal}
    <div>
      <dt class="muted">{tr('Terminal')}</dt>
      <dd data-testid="command-terminal"><SafeText value={command.terminal} max={64} /></dd>
    </div>
  {/if}
  {#if command.input}
    <div>
      <dt class="muted">{tr('Process')}</dt>
      <dd data-testid="command-input"><SafeText value={command.input} max={64} /></dd>
    </div>
  {:else}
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
  {/if}
  <div>
    <dt class="muted">{command.input ? (lines > 1 ? trn(lines, 'Text, {n} line', 'Text, {n} lines', { n: String(lines) }) : tr('Text')) : tr('Exact line')}</dt>
    <dd class="line">
      <code class="mono" data-testid="command-line"><SafeText value={command.line} max={9000} /></code>
      <CopyButton text={visibleProse(command.line)} what={tr('Copy the line')} testid="command-line-copy" />
    </dd>
  </div>
  {#if folder}
    <div>
      <dt class="muted">{tr('Folder')}</dt>
      <dd data-testid="command-folder"><PathText value={folder} copy={tr('Copy the path')} /></dd>
    </div>
  {/if}
  <div>
    <dt class="muted">{tr('How it runs')}</dt>
    <dd data-testid="command-how">
      {#if command.input}
        {tr('The program already runs. It gets this text as if you typed it.')}
      {:else if command.background}
        {command.limit_secs !== undefined
          ? tr('In the background. Stopped after {time} at the latest.', { time: secs(command.limit_secs) })
          : tr('In the background. No time limit.')}
      {:else}
        {command.at_limit === 'background'
          ? tr('Galamay waits up to {time} for it; if it still runs then, it goes on in the background.', { time: secs(command.wait_secs) })
          : tr('Galamay waits up to {time} for it; if it still runs then, it is stopped.', { time: secs(command.wait_secs) })}
      {/if}
    </dd>
  </div>
</dl>

<style>
  .command {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
  }

  .command > div {
    display: grid;
    /* The same columns as the facts below it (ApprovalCall). */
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

  .risk {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
  }

  code {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>

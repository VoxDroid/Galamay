<script lang="ts">
  // A command the AI asks to run (protocol section 3, `command`): what it is
  // and what it can do, then the program, every argument and the exact
  // command line in full (wrapped, never cut, hidden characters shown as
  // marked escapes), the folder it runs in, and in words whether it runs in
  // the background and how long Galamay waits for it or lets it run.
  import type { CommandPreview } from '../../shared/protocol.ts';
  import { durationText } from '../lib/text.ts';
  import PathText from './PathText.svelte';
  import RawText from './RawText.svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  let { command, folder }: { command: CommandPreview; folder: string | null } = $props();

  // Line breaks in typed text are kept, so the rest can be out of sight: the count says it is there.
  const lines = $derived(command.line.split('\n').length);
  const secs = (n: number): string => durationText(n * 1000);
  const how = $derived.by(() => {
    if (command.input !== undefined) return tr('The program {input} already runs. It gets this text as if you typed it.', { input: command.input });
    const wait = secs(command.wait_secs);
    if (command.background) {
      return command.limit_secs !== undefined
        ? tr('It runs in the background. Galamay waits {wait} before the AI hears from it. It is stopped after {limit} if it is still running.', { wait, limit: secs(command.limit_secs) })
        : tr('It runs in the background. Galamay waits {wait} before the AI hears from it.', { wait });
    }
    return command.at_limit === 'stop'
      ? tr('It runs in the foreground. Galamay waits up to {wait} for it to end; after that it is stopped.', { wait })
      : tr('It runs in the foreground. Galamay waits up to {wait} for it to end; after that it goes on in the background.', { wait });
  });
</script>

<div class="command" data-testid="approval-command">
  <p class="strong">{command.input !== undefined ? tr('Type into a running command.') : command.terminal !== undefined ? tr('Run a line in the terminal {terminal}.', { terminal: command.terminal }) : tr('Run a command.')}</p>
  <p class="sm warn" data-testid="command-warning">{tr('Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay.')}</p>
  <dl class="parts sm">
    <div>
      <dt class="muted">{tr('Program')}</dt>
      <dd><RawText value={command.program} testid="command-program" /></dd>
    </div>
    {#if command.input === undefined}
      <div>
        <dt class="muted">{command.args.length === 0 ? tr('Arguments') : trn(command.args.length, '{n} argument', '{n} arguments')}</dt>
        <dd>
          {#if command.args.length === 0}
            <span class="muted">{tr('None.')}</span>
          {:else}
            <ol class="plain args">
              {#each command.args as arg, i (i)}
                <li><RawText value={arg} testid="command-arg" /></li>
              {/each}
            </ol>
          {/if}
        </dd>
      </div>
    {/if}
    <div>
      <dt class="muted">{command.input !== undefined ? (lines > 1 ? trn(lines, 'Text, {n} line', 'Text, {n} lines', { n: String(lines) }) : tr('Text')) : tr('Command line')}</dt>
      <dd><RawText value={command.line} testid="command-line" /></dd>
    </div>
    {#if folder !== null}
      <div>
        <dt class="muted">{tr('In the folder')}</dt>
        <dd><PathText value={folder} testid="command-folder" copy={tr('Copy the path')} /></dd>
      </div>
    {/if}
  </dl>
  <p class="sm" data-testid="command-how">{how}</p>
</div>

<style>
  .command {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .warn {
    font-weight: var(--gm-weight-strong);
  }

  .parts {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
    min-width: 0;
  }

  .parts dd {
    margin: var(--gm-space-1) 0 0;
    min-width: 0;
  }

  .args {
    display: grid;
    gap: var(--gm-space-1);
  }

  /* Shown in full: never in a box that scrolls out of sight. */
  .command :global(.raw-text) {
    max-height: none;
    overflow: visible;
    padding: var(--gm-space-1) var(--gm-space-2);
  }
</style>

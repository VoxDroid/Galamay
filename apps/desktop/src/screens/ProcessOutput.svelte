<script lang="ts">
  // A process's output as it comes. New lines are fetched when the engine
  // says there are more (at most four times a second); at most KEEP lines
  // are kept here, the full output stays in the log. The newest line stays in
  // view while the box is scrolled to its end; scrolled up, it stays where it
  // is. What can be done with the process stands below, beside Copy.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ProcessInfo } from '../lib/types.ts';
  import { AppFailure } from '../lib/backend.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { visibleProse } from '../lib/text.ts';
  import { untrack, type Snippet } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  /** Most lines kept on screen. */
  const KEEP = 2000;
  /** Lines asked for at once. */
  const PAGE = 500;
  /** Read before an error line by screen readers. */
  const ERR_WORD = `${tr('Error output:')} `;

  let { app, process, actions }: { app: AppState; process: ProcessInfo; actions?: Snippet | undefined } = $props();

  interface Line {
    n: number;
    err: boolean;
    text: string;
  }

  let lines = $state<Line[]>([]);
  let next = $state(0);
  let gap = $state<string | null>(null);
  let dropped = $state(false);
  let error = $state<string | null>(null);
  let follow = $state(true);
  let box = $state<HTMLOListElement | null>(null);
  let loading = false;
  /** How often new lines were announced, to see whether more came while a page was being read. */
  let asked = 0;

  /** `<n> <o|e> <seconds>| <text>` */
  function parse(raw: string): Line {
    const m = /^(\d+) ([oe]) [\d.]+\| ?/u.exec(raw);
    if (!m) return { n: 0, err: false, text: raw };
    return { n: Number(m[1]), err: m[2] === 'e', text: raw.slice(m[0].length) };
  }

  /** `announced`: how many lines the engine last said there are. */
  async function load(announced: number | undefined): Promise<void> {
    asked += 1;
    if (loading) return;
    loading = true;
    const at = asked;
    try {
      const total = announced ?? process.output_lines;
      let from = next === 0 ? Math.max(1, total - PAGE + 1) : next;
      for (let round = 0; round < 8; round++) {
        const page = await app.backend.processOutput(process.id, from, PAGE);
        if (page.gap && next === 0) gap = page.gap;
        const fresh = page.lines.map(parse);
        if (fresh.length === 0) break;
        let all = [...lines, ...fresh];
        if (all.length > KEEP) {
          all = all.slice(-KEEP);
          dropped = true;
        }
        lines = all;
        from = page.to + 1;
        next = from;
        if (page.to >= page.total) break;
      }
      if (next === 0) next = from;
      error = null;
    } catch (e) {
      error = AppFailure.from(e).message;
    } finally {
      loading = false;
    }
    if (asked !== at && error === null) void load(app.outputLines[process.id]);
    if (follow) queueMicrotask(() => box?.scrollTo({ top: box.scrollHeight }));
  }

  $effect(() => {
    // Again whenever the engine says the process wrote more.
    const announced = app.outputLines[process.id];
    untrack(() => void load(announced));
  });

  function onscroll(e: UIEvent & { currentTarget: HTMLElement }): void {
    const box = e.currentTarget;
    follow = box.scrollHeight - box.scrollTop - box.clientHeight < 8;
  }

  $effect(() => {
    if (follow) box?.scrollTo({ top: box.scrollHeight });
  });
</script>

<div class="output" data-testid="process-output">
  {#if gap}<p class="muted sm" data-testid="output-gap"><SafeText value={say(gap)} max={300} /></p>{/if}
  {#if dropped}<p class="muted sm">{tr('Only the newest {count} lines are shown here; the log holds all of it.', { count: KEEP })}</p>{/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="output-error" />{/if}
  {#if lines.length === 0}
    <p class="muted sm" data-testid="output-none">{tr('No output yet.')}</p>
  {:else}
    <!-- The box is focused to be scrolled with the keyboard. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <ol class="lines mono sm" bind:this={box} {onscroll} tabindex="0" aria-label={tr('Output')} aria-live="off" data-testid="output-lines">
      {#each lines as l, i (i)}
        <li data-err={l.err}>
          {#if l.err}<span class="stream faint">{tr('err')}</span><span class="visually-hidden">{ERR_WORD}</span>{/if}<SafeText value={l.text} max={4000} />
        </li>
      {/each}
    </ol>
  {/if}
  <div class="bar">
    {@render actions?.()}
    {#if lines.length > 0}<CopyButton text={lines.map((l) => visibleProse(l.text)).join('\n')} what={tr('Copy the output shown')} testid="output-copy" />{/if}
  </div>
</div>

<style>
  .output {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-2);
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .lines {
    margin: 0;
    padding: var(--gm-space-2) var(--gm-space-3);
    list-style: none;
    max-height: min(320px, 45vh);
    overflow: auto;
    border: var(--gm-border-hair) solid var(--gm-line);
    border-radius: var(--gm-radius-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .lines:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .stream {
    margin-right: var(--gm-space-2);
  }
</style>

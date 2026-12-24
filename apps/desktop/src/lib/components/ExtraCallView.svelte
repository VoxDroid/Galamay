<script lang="ts">
  // What an approval of a clipboard or screen call shows: the text the AI
  // would read or write, or the picture it would receive, and for a window the
  // choice the user makes here. The engine hands over exactly what is shown.
  import type { AppState } from '../state.svelte.ts';
  import type { CallPreview, WindowChoice } from '../types.ts';
  import ExactText from './ExactText.svelte';
  import SafeText from './SafeText.svelte';
  import Alert from './Alert.svelte';
  import { EXTRA_CALL_WORDS as W } from '../text.ts';

  import type { Action } from 'svelte/action';
  import { language, num, say, tr, trn } from '../../generated/i18n/tr.ts';
  import Tr from '../../generated/i18n/Tr.svelte';

  /** `end`: marks the end of a text in its box, which has to have been on screen before an answer. */
  let { app, task, call, end }: { app: AppState; task: string; call: CallPreview; end: Action<Element> } = $props();

  const extra = $derived(call.extra);
  const writes = $derived(extra?.kind === 'clipboard_write');
  const reads = $derived(extra?.kind === 'clipboard_read');

  let windows = $state<WindowChoice[] | null>(null);
  let picked = $state<number | null>(null);
  let error = $state<string | null>(null);

  async function load(): Promise<void> {
    error = null;
    try {
      windows = await app.captureWindows();
    } catch (e) {
      error = e instanceof Error ? say(e.message) : tr('The windows could not be listed.');
    }
  }

  async function choose(): Promise<void> {
    if (picked === null) return;
    error = null;
    const r = await app.chooseWindow(task, call.call_id, picked);
    if (!r.ok) error = r.error.message;
  }

  function size(n: number): string {
    if (n < 1024 * 1024) return tr('{n} KB', { n: String(Math.max(1, Math.round(n / 1024))) });
    const mb = (n / (1024 * 1024)).toFixed(1);
    return tr('{n} MB', { n: language() === 'en' ? mb : num(Number(mb), { minimumFractionDigits: 1 }) });
  }

  /** A screen is named by Galamay; a window's name is its program's and stays as it is. */
  const shownName = (what: string): string => (/^Screen \d+$/.test(what) ? say(what) : what);
</script>

{#if extra}
  <div class="extra" data-testid="extra-call" data-kind={extra.kind}>
    {#if reads}
      <p class="strong">{W.readTitle}</p>
      <p class="sm muted">{W.readNote}</p>
      {#if extra.text}
        <pre class="mono sm shown" data-testid="extra-text"><ExactText value={extra.text} /><span class="end" aria-hidden="true" use:end></span></pre>
        {#if !extra.text_complete}
          <p class="sm strong" data-testid="extra-text-cut">
            {trn(
              extra.text_chars ?? 0,
              'Only the start is shown here. The clipboard holds {n} character; the AI receives at most the first {max}.',
              'Only the start is shown here. The clipboard holds {n} characters; the AI receives at most the first {max}.',
              { max: 6000 },
            )}
          </p>
        {/if}
      {:else}
        <p class="sm" data-testid="extra-empty">{W.readEmpty}</p>
      {/if}
    {:else if writes}
      <p class="strong">{W.writeTitle}</p>
      <p class="sm muted">{W.writeNote}</p>
      {#if call.external}
        <pre class="mono sm shown" data-testid="extra-text"><ExactText value={call.external.arguments} /><span class="end" aria-hidden="true" use:end></span></pre>
        {#if !call.external.complete}<p class="sm strong" data-testid="extra-text-cut">{tr('Not all of it is shown.')}</p>{/if}
      {/if}
      <p class="sm" data-testid="extra-size">{trn(extra.text_chars ?? 0, '{n} characters in all.', '{n} characters in all.')}</p>
    {:else if extra.choose_window}
      <p class="strong">{W.chooseTitle}</p>
      <p class="sm muted">{W.chooseNote}</p>
      {#if windows === null}
        <div><button type="button" class="btn btn-outline" data-testid="windows-load" onclick={() => void load()}>{W.chooseLoad}</button></div>
      {:else if windows.length === 0}
        <p class="sm" data-testid="windows-none">{W.chooseNone}</p>
      {:else}
        <ul class="windows" data-testid="windows">
          {#each windows as w (w.id)}
            <li>
              <label class="win">
                <input type="radio" name={`win-${call.call_id}`} checked={picked === w.id} onchange={() => (picked = w.id)} data-testid="window-option" />
                <span><span class="strong"><SafeText value={w.app} max={80} oneLine /></span> <SafeText value={w.title} max={160} oneLine /></span>
              </label>
            </li>
          {/each}
        </ul>
        <div>
          <button type="button" class="btn btn-outline" data-testid="window-choose" disabled={picked === null} onclick={() => void choose()}>{W.chooseButton}</button>
        </div>
      {/if}
    {:else if extra.image}
      <p class="strong">{W.screenTitle}</p>
      <p class="sm muted">{W.screenNote}</p>
      <img
        class="shot"
        data-testid="extra-image"
        src={`data:${extra.image.mime};base64,${extra.image.data}`}
        alt={tr('Preview of {what}', { what: shownName(extra.image.what) })}
      />
      {@const image = extra.image}
      <p class="sm" data-testid="extra-image-facts">
        <Tr text={'{what}: {width} by {height} pixels, {size}.'} vars={{ width: String(image.width), height: String(image.height), size: size(image.bytes) }}>
          {#snippet what()}<SafeText value={shownName(image.what)} max={200} oneLine />{/snippet}
        </Tr>
      </p>
    {/if}
    {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="extra-error" />{/if}
  </div>
{/if}

<style>
  .extra {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .shown {
    margin: 0;
    padding: var(--gm-space-3);
    max-height: 320px;
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
  }

  .end {
    display: block;
    height: 1px;
  }

  .shot {
    max-width: 100%;
    max-height: 280px;
    object-fit: contain;
    justify-self: start;
    border: var(--gm-border-hair) solid var(--gm-line);
    border-radius: var(--gm-radius-sm);
  }

  .windows {
    list-style: none;
    margin: 0;
    padding: var(--gm-space-3) var(--gm-space-4);
    display: grid;
    gap: var(--gm-space-2);
    max-height: 240px;
    overflow-y: auto;
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
  }

  .win {
    display: flex;
    gap: var(--gm-space-3);
    align-items: baseline;
    cursor: pointer;
  }
</style>

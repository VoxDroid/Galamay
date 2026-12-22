<script lang="ts">
  import { pacingDefaultMs, pacingFor } from '../../background/pacing.ts';
  // The block at the top of the side panel: how Galamay works in this
  // browser (every chat, only the chats the user chooses, or off), on or off
  // on the site of the tab shown, using it in the chat shown, and whether
  // Galamay's own text in the chat is collapsed into a chip, and whether it
  // presses Skip on a site's "which reply is better" question. The settings are
  // kept by the background with the send records, so they outlive a browser
  // restart, and applied at once to every open chat page.
  // What is set once (the pace, collapsing, Skip) is folded under "More
  // settings", so the task comes first in a narrow panel.
  // The app's approval mode follows this block (ApprovalModeRow.svelte).
  import type { Snippet } from 'svelte';
  import type { Mode, Settings, TaskView } from '../../shared/internal.ts';
  import Alert from './Alert.svelte';
  import { tr } from '../../generated/i18n/tr.ts';
  import Tr from '../../generated/i18n/Tr.svelte';

  let {
    settings,
    site,
    chat,
    task,
    onmode,
    onswitch,
    onuse,
    oncollapse,
    onskipcard,
    onagain,
    onpacing,
    more,
  }: {
    settings: Settings;
    /** The supported site of the tab shown, if any. */
    site: { id: string; name: string } | null;
    /** The chat page of the tab shown, when it is one Galamay can work in, and whether Galamay is used in it. */
    chat: { inUse: boolean } | null;
    /** The latest task of the tab shown. */
    task: TaskView | null;
    onmode: (mode: Mode) => void;
    onswitch: (on: boolean, provider: string) => void;
    onuse: (on: boolean) => void;
    oncollapse: (on: boolean) => void;
    /** Turns pressing Skip on a site's "which reply is better" question on or off. */
    onskipcard?: (on: boolean) => void;
    /** Puts Galamay's instructions in front of the next message in this chat once more. */
    onagain: () => void;
    /** Sets the shortest time between Galamay's messages on the site shown, in ms. */
    onpacing?: (ms: number, provider: string) => void;
    /** What else belongs with the folded settings. */
    more?: Snippet;
  } = $props();

  const pacingSecs = $derived(site === null ? 0 : pacingFor(site.id, settings.pacing[site.id]) / 1000);
  const pacingDefaultSecs = $derived(site === null ? 0 : pacingDefaultMs(site.id) / 1000);
  function setPacing(raw: string, provider: string): void {
    const secs = Number(raw);
    if (raw.trim() === '' || !Number.isFinite(secs)) return;
    onpacing?.(Math.min(60, Math.max(0, secs)) * 1000, provider);
  }

  const MODE_WORDS: ReadonlyArray<{ mode: Mode; words: string }> = [
    { mode: 'every', words: tr('Every chat') },
    { mode: 'ask', words: tr('Only when I ask') },
    { mode: 'off', words: tr('Off') },
  ];

  const siteOn = $derived(site === null || !settings.offSites.includes(site.id));
  const asking = $derived(settings.mode === 'ask' && siteOn);
  const here = $derived(siteOn && (settings.mode === 'every' || (settings.mode === 'ask' && chat?.inUse === true)));
  /** A task of this tab that still waits for something from the chat page. */
  const held = $derived(task !== null && task.gone !== true && (task.state === 'running' || task.state === 'waiting_approval' || task.state === 'paused'));
  /** "Send Galamay's instructions again" was pressed for the chat shown. */
  let againAsked = $state(false);
  $effect(() => {
    // Galamay no longer works here: the note was about something else. (Another tab shown makes a new block.)
    if (chat === null || !here) againAsked = false;
  });
</script>

<section class="switches" data-testid="switches" data-mode={settings.mode} aria-label={tr('How Galamay works')}>
  <fieldset class="modes">
    <legend class="strong">{tr('Galamay works in')}</legend>
    <div class="options">
      {#each MODE_WORDS as m (m.mode)}
        <label class="option" class:chosen={settings.mode === m.mode}>
          <input
            type="radio"
            name="galamay-mode"
            value={m.mode}
            checked={settings.mode === m.mode}
            data-testid="mode-{m.mode}"
            onchange={() => onmode(m.mode)}
          />
          <span>{m.words}</span>
        </label>
      {/each}
    </div>
  </fieldset>
  {#if settings.mode === 'off'}
    <p class="sm muted" data-testid="off-note">
      {tr('Galamay leaves every chat page alone: nothing is added to your messages, nothing is typed and nothing is read. The link to the app stays.')}
    </p>
  {:else if settings.mode === 'ask'}
    <p class="sm muted" data-testid="ask-note">
      {tr('Galamay works only in the chats you choose here. In any other chat nothing is added to your messages, nothing is typed and nothing is read.')}
    </p>
  {/if}
  {#if settings.mode !== 'off' && site !== null}
    <label class="switch sm">
      <input type="checkbox" role="switch" checked={siteOn} data-testid="switch-site" onchange={(e) => onswitch(e.currentTarget.checked, site.id)} />
      <span>{tr('On {name}', { name: site.name })}</span>
    </label>
    {#if !siteOn}
      <p class="sm muted" data-testid="site-off-note">{tr('Galamay leaves {name} alone and works on the other chat sites.', { name: site.name })}</p>
    {/if}
  {/if}
  {#if asking && chat !== null}
    {#if chat.inUse}
      <div class="use" data-testid="in-use">
        <p class="sm"><span class="strong">{tr('Galamay is used in this chat.')}</span></p>
        <button type="button" class="btn btn-outline" data-testid="stop-chat" onclick={() => onuse(false)}>{tr('Stop using Galamay in this chat')}</button>
      </div>
    {:else}
      <div class="use" data-testid="not-in-use">
        <button type="button" class="btn btn-accent" data-testid="use-chat" onclick={() => onuse(true)}>{tr('Use Galamay in this chat')}</button>
        <p class="sm muted">{tr("Galamay's instructions go in front of your next message here, once.")}</p>
      </div>
    {/if}
  {/if}
  {#if !here && held}
    {#if settings.mode === 'ask' && siteOn}
      <Alert kind="note" text={tr('Galamay is not in use in this chat. Choose Use Galamay in this chat to let the task go on.')} testid="switched-off-task" />
    {:else}
      <Alert kind="note" text={tr('Galamay is switched off in the browser. Switch it on to let the task go on.')} testid="switched-off-task" />
    {/if}
  {/if}
  {#if settings.mode !== 'off'}
    <details class="more" data-testid="more-settings">
      <summary class="strong sm">{tr('More settings')}</summary>
      <div class="folded">
        {#if here && chat !== null}
          <div class="again">
            <button
              type="button"
              class="text-btn sm"
              data-testid="instructions-again"
              onclick={() => {
                onagain();
                againAsked = true;
              }}>{tr("Send Galamay's instructions again")}</button
            >
            {#if againAsked}
              <p class="sm muted" data-testid="instructions-again-note" role="status">
                {tr("Galamay's instructions go in front of your next message in this chat, once more. Use this when the AI seems to have lost them.")}
              </p>
            {/if}
          </div>
        {/if}
        {#if site !== null && siteOn && onpacing}
          <div class="pacing">
            <label class="sm">
              <Tr text={"Shortest time between Galamay's messages on {site} {input} s"} vars={{ site: site.name }}>
                {#snippet input()}<input
                    type="number"
                    min="0"
                    max="60"
                    step="0.5"
                    value={pacingSecs}
                    data-testid="pacing"
                    onchange={(e) => setPacing(e.currentTarget.value, site.id)}
                  />{/snippet}
              </Tr>
            </label>
            <p class="sm muted" data-testid="pacing-note">{tr('Chat sites can slow down or stop answers that arrive too quickly; your own messages are never held. Without a change from you the time on {name} is {pacingDefaultSecs} s, and each message may wait up to a quarter longer, at random.', { name: site.name, pacingDefaultSecs })}</p>
          </div>
        {/if}
        <label class="switch sm">
          <input type="checkbox" checked={settings.collapse} data-testid="switch-collapse" onchange={(e) => oncollapse(e.currentTarget.checked)} />
          <span>{tr("Collapse Galamay's text in the chat (instructions, results and the AI's requests show as one line with Show)")}</span>
        </label>
        {#if onskipcard}
          <div class="skip">
            <label class="switch sm">
              <input type="checkbox" role="switch" checked={settings.skipCard} data-testid="switch-skip-card" onchange={(e) => onskipcard(e.currentTarget.checked)} />
              <span>{tr("Skip a site's 'which reply is better' question")}</span>
            </label>
            <p class="sm muted">{tr('ChatGPT sometimes writes two replies and asks which is better. Galamay presses Skip so the task goes on.')}</p>
          </div>
        {/if}
        {@render more?.()}
      </div>
    </details>
  {/if}
</section>

<style>
  .switches {
    display: grid;
    gap: var(--gm-space-2);
  }

  .more > summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    width: fit-content;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .folded {
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-2) 0 var(--gm-space-3);
  }

  .again {
    display: grid;
    gap: var(--gm-space-1);
    justify-items: start;
  }

  .modes {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }

  .modes legend {
    padding: 0;
    margin-bottom: var(--gm-space-2);
  }

  .options {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2);
  }

  .option {
    display: inline-flex;
    align-items: center;
    gap: var(--gm-space-2);
    min-height: var(--gm-hit-min);
    padding: 0 var(--gm-space-3);
    border: var(--gm-border-hair) solid var(--gm-line);
    border-radius: var(--gm-radius-sm);
    cursor: pointer;
  }

  .option.chosen {
    border-color: var(--gm-keyline);
    background: var(--gm-surface);
  }

  .switch {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .use {
    display: grid;
    gap: var(--gm-space-2);
    justify-items: start;
  }

  .skip {
    display: grid;
    gap: var(--gm-space-1);
  }

  .pacing {
    display: grid;
    gap: var(--gm-space-1);
  }

  .pacing input {
    width: 5em;
    margin-left: var(--gm-space-1);
  }
</style>

<script lang="ts">
  // Home: what happens now. While an AI works, its task list is the page; when
  // a question waits, the arm holds it up; when nothing happens, a chat is
  // one click away and the last work can be undone. A copy that is not set up
  // yet shows the setup instead.
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import type { HistoryRow } from '../lib/types.ts';
  import { groupByChat } from '../lib/chat.ts';
  import { hasArm } from '../lib/look.ts';
  import { refocus } from '../lib/focus.ts';
  import { TASK_LOOK, browserText, when } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Chip from '../lib/components/Chip.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import FirstSetupNote from '../lib/components/FirstSetupNote.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import ProgramLine from '../lib/components/ProgramLine.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import ChatAccessBlock from './ChatAccessBlock.svelte';
  import LiveChat from './LiveChat.svelte';
  import SetupPanel from './SetupPanel.svelte';
  import UndoReportView from './UndoReportView.svelte';
  import { older } from '../lib/version.ts';
  import { onMount } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, go }: { app: AppState; go: (s: Screen) => void } = $props();

  /** Sites offered on Home; the rest are one click further. */
  const SITES_SHOWN = 4;
  const LATELY = 4;

  const s = $derived(app.status);
  const paired = $derived(s?.paired_origin != null);
  const connected = $derived(s?.connected === true);
  const starting = $derived(app.engine.state !== 'running' || !s);
  const folders = $derived(app.scopes.length);
  const browser = $derived(browserText(s?.paired?.client ? { browser: s.paired.client.browser } : null));

  const waiting = $derived(app.waitingCount + app.pendingPlans.length);
  const live = $derived(app.history.filter((h) => h.live));
  /** A copy that has worked before stays on this page, also when its last folder was taken away; so does one with something going on. */
  const setUp = $derived(starting || waiting > 0 || live.length > 0 || (paired && (folders > 0 || app.history.length > 0)));
  const chats = $derived(groupByChat(live));
  const lately = $derived(app.history.filter((h) => !h.live).slice(0, LATELY));
  /** Programs still running that no chat at work above has. */
  const left = $derived(app.runningProcesses.filter((p) => !live.some((h) => h.task === p.task || (h.chat?.chat && h.chat.chat === p.chat))));
  const firstRun = $derived(connected && app.history.length === 0);

  onMount(() => {
    void app.loadSites();
  });

  // The first time everything stands, Galamay tries it and says only what does not work.
  $effect(() => {
    if (firstRun && setUp && app.selfCheck === null) void app.runSelfCheck();
  });
  const problems = $derived(firstRun ? (app.selfCheck ?? []).filter((l) => l.state === 'problem') : []);

  /** The sites used last come first. */
  const sites = $derived.by(() => {
    const all = app.sites?.sites ?? [];
    const used = app.history.map((h) => h.chat?.site);
    const rank = (id: string): number => (used.includes(id) ? used.indexOf(id) : used.length + 1);
    return [...all].sort((a, b) => rank(a.id) - rank(b.id)).slice(0, SITES_SHOWN);
  });

  const headline = $derived.by(() => {
    if (waiting > 0) return trn(waiting, 'One question for you', '{n} questions for you');
    if (starting) return tr('Galamay is starting.');
    if (live.length > 0) {
      if (live.every((h) => h.state === 'paused')) return tr('Paused');
      return chats.length > 1 ? trn(chats.length, '{n} chat is working', '{n} chats are working') : tr('Working');
    }
    if (!connected) return browser ? tr('{browser} is not connected', { browser }) : tr('Your browser is not connected');
    if (folders === 0) return tr('No folder to work in');
    return firstRun ? tr('Ready. Ask something.') : tr('All clear');
  });

  const lead = $derived.by(() => {
    if (starting) return tr('This takes a moment.');
    if (!connected) {
      if (s?.other_browser) return tr('Another browser tried to connect. Galamay works with one at a time.');
      return tr('Open it, and it connects by itself.');
    }
    if (folders === 0) return tr('Until you add one, the AI can see and change nothing here.');
    return tr('Ask in a chat. What the AI does shows up here.');
  });

  // The folder of a new copy is empty, so it is asked to make something where it may.
  const FIRST_ASK = $derived(app.scopes.some((f) => f.access === 'read_write') ? tr('Make a file called shopping.md with what I need for pancakes.') : tr('List what is in my folder and tell me what each file is.'));

  let error = $state<string | null>(null);
  let undoing = $state<string | null>(null);
  let undoButton = $state<HTMLButtonElement | null>(null);

  async function openSite(id: string): Promise<void> {
    const r = await app.openSite(id);
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }

  async function undo(h: HistoryRow): Promise<void> {
    const r = await app.undo(h.task, null);
    undoing = null;
    error = r.ok || r.error.code === 'busy' ? null : r.error.message;
  }

  async function takeOffer(): Promise<void> {
    const r = await app.takeOpenDefaults();
    error = r.ok ? null : r.error.message;
  }
</script>

<section aria-labelledby="status-title" class="screen">
  {#if app.notices.length > 0}
    <ul class="notices" data-testid="notices" aria-label={tr('Notices')}>
      {#each app.notices as n (n.id)}
        <li>
          <p class="sm"><SafeText value={say(n.text)} max={400} /></p>
          <button type="button" class="text-btn sm" onclick={() => app.dismissNotice(n.id)}>{tr('Dismiss')}</button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if !setUp}
    <SetupPanel {app} />
  {:else}
    {#if waiting > 0 || live.length === 0}
      <div class="hero" class:arm={hasArm(app.look)} data-hero>
        <h1 id="status-title" class="display d3" data-testid="status-headline" data-clear>{headline}</h1>
        {#if waiting > 0}
          <div><button type="button" class="btn btn-ink big" data-testid="read-it" onclick={() => go('approvals')}>{waiting === 1 ? tr('Read it') : tr('Read them')}</button></div>
        {:else}
          <p class="lg lead" data-clear>{lead}</p>
          {#if connected && folders === 0}
            <div><button type="button" class="btn btn-ink" data-testid="home-folder" onclick={() => go('folders')}>{tr('Add a folder')}</button></div>
          {:else if connected && sites.length > 0}
            <div class="sites" data-testid="home-sites">
              {#each sites as site (site.id)}
                <button type="button" class="btn btn-outline" disabled={app.busy.has(`open-site:${site.id}`)} onclick={() => void openSite(site.id)}><SafeText value={site.name} max={40} oneLine /></button>
              {/each}
              <button type="button" class="text-btn" data-testid="home-all-sites" onclick={() => go('pairing')}>{tr('All sites')}</button>
            </div>
          {:else if !starting && !connected}
            <div><button type="button" class="btn btn-outline" data-testid="home-browser" onclick={() => go('pairing')}>{tr('Browser settings')}</button></div>
          {/if}
        {/if}
      </div>
    {:else}
      <h1 id="status-title" class="display d3" data-testid="status-headline">{headline}</h1>
    {/if}

    {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="home-error" />{/if}

    {#if firstRun && live.length === 0}
      <p data-testid="try-it"><span class="muted">{tr('For example:')}</span> <q>{FIRST_ASK}</q> <CopyButton text={FIRST_ASK} what={tr('Copy the example')} /></p>
    {/if}

    <FirstSetupNote {app} {go} />

    {#if app.openOffer && app.mode !== null && app.mode !== 'bypass'}
      <div class="offer raised" data-testid="open-offer">
        <p class="lg strong">{tr('Galamay can now work without asking.')}</p>
        <p class="muted">{tr('It then works without asking, also with your connected programs. A short list still asks. File changes can be undone. Commands and other programs cannot, and they reach the whole computer.')}</p>
        <div class="row">
          <button type="button" class="btn btn-ink" data-testid="offer-take" disabled={app.busy.has('mode')} onclick={() => void takeOffer()}>{tr('Let it work')}</button>
          <button type="button" class="btn btn-outline" data-testid="offer-leave" disabled={app.busy.has('mode')} onclick={() => void app.dismissOpenOffer()}>{tr('Keep it as it is')}</button>
        </div>
      </div>
    {/if}

    {#if connected && older(s?.ext_version ?? '', app.appVersion)}
      <p class="old" data-testid="extension-old">
        {tr('Your browser still runs an older Galamay extension, which may say wrong things about what asks.')}
        <button type="button" class="text-btn" data-testid="extension-old-go" onclick={() => go('pairing')}>{tr('Update it')}</button>
      </p>
    {/if}

    {#each problems as l (l.check)}
      <Alert kind="failed" text={say(l.detail)} testid="home-problem" />
    {/each}

    {#if live.length > 0}
      <ul class="chats">
        {#each chats as g (g.key)}<LiveChat {app} group={g} />{/each}
      </ul>
    {/if}

    {#if left.length > 0}
      <div>
        <h2 class="display d1">{tr('Still running')}</h2>
        <ul class="plain" data-testid="home-programs">
          {#each left as p (p.id)}<ProgramLine {app} program={p} />{/each}
        </ul>
      </div>
    {/if}

    {#if app.update.state === 'available'}
      {@const newer = app.update.version}
      <div class="update" data-testid="update-note">
        <p><span class="strong"><Tr text={'Galamay {release} is out.'}>{#snippet release()}<SafeText value={newer} max={40} oneLine />{/snippet}</Tr></span></p>
        <button type="button" class="btn btn-outline" onclick={() => go('about')}>{tr('See what is new')}</button>
      </div>
    {/if}

    {#if lately.length > 0}
      <div>
        <h2 class="display d1">{tr('Lately')}</h2>
        <ul class="lately" data-testid="lately">
          {#each lately as h, i (h.task)}
            {@const report = app.undoReports[h.task]}
            <li>
              <div class="line">
                <button type="button" class="row-btn late" data-testid="lately-open" onclick={() => app.showTask(h.task)}>
                  <span class="one">{#if h.goal}<SafeText value={h.goal} max={90} oneLine />{:else}<span class="muted">{tr('No request was recorded')}</span>{/if}</span>
                  <span class="muted sm"
                    >{when(h.started_at)}{#if h.todo}<span data-testid="lately-todo">{`, ${tr('to-do {done} of {n}', { done: String(h.todo.done), n: String(h.todo.total) })}`}</span>{/if}</span
                  >
                </button>
                {#if i === 0 && (h.undoable ?? 0) > 0 && undoing !== h.task}
                  <button type="button" class="btn btn-outline" data-testid="lately-undo" bind:this={undoButton} disabled={app.busy.has(`undo:${h.task}`)} onclick={() => (undoing = h.task)}>{tr('Undo')}</button>
                {/if}
                <Chip look={TASK_LOOK[h.state]} />
              </div>
              {#if undoing === h.task}
                <Confirm
                  question={h.undoable === 1 ? tr('Undo the change this task made?') : trn(h.undoable ?? 0, 'Undo all {n} changes this task made?', 'Undo all {n} changes this task made?')}
                  confirmLabel={tr('Undo')}
                  cancelLabel={tr('Keep the changes')}
                  changesFiles
                  busy={app.busy.has(`undo:${h.task}`)}
                  testid="lately-undo-confirm"
                  onconfirm={() => void undo(h)}
                  oncancel={() => {
                    undoing = null;
                    refocus(() => undoButton);
                  }}
                >
                  {tr('The files go back to how they were. A file changed again since is left alone. What commands did stays.')}
                </Confirm>
              {/if}
              {#if report}<UndoReportView {report} />{/if}
            </li>
          {/each}
        </ul>
      </div>
    {/if}

    <ChatAccessBlock {app} />
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-6);
  }

  .hero {
    display: grid;
    align-content: start;
    gap: var(--gm-space-3);
  }

  /* Room for the arm at the right, and under it. */
  .hero.arm {
    min-height: 236px;
    padding-right: min(304px, 54%);
  }

  /* No room beside the words: the arm stays away, and the words take the width. */
  @media (max-width: 900px) {
    .hero.arm {
      min-height: 0;
      padding-right: 0;
    }
  }

  .hero h1 {
    max-width: 12em;
  }

  .lead {
    max-width: 26em;
    color: var(--gm-text-muted);
  }

  .big {
    margin-top: var(--gm-space-4);
    min-height: 46px;
    padding: 0 var(--gm-space-6);
  }

  .sites,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3) var(--gm-space-4);
  }

  .sites {
    margin-top: var(--gm-space-3);
  }

  .offer {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
    padding: var(--gm-space-5) var(--gm-space-6);
  }

  .chats,
  .plain,
  .lately,
  .notices {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .chats {
    display: grid;
    gap: var(--gm-space-5);
  }

  .plain {
    margin-top: var(--gm-space-2);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .update,
  .notices li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-3) var(--gm-space-5);
    max-width: 760px;
    padding: var(--gm-space-2) 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .notices p {
    flex: 1;
    min-width: 12em;
  }

  .lately {
    margin-top: var(--gm-space-2);
  }

  .lately > li {
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .line {
    display: flex;
    align-items: center;
    gap: var(--gm-space-4);
  }

  .late {
    flex: 1;
    display: grid;
    min-width: 0;
    /* The words stay in line with the heading; the hover colour reaches past them. */
    margin-left: calc(-1 * var(--gm-space-3));
    padding: var(--gm-space-3);
    border: 0;
    border-radius: var(--gm-radius-sm);
    background: none;
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color var(--gm-dur-tap) var(--gm-ease-reach);
  }

  .late:hover {
    background: var(--gm-sunk);
  }

  .one {
    min-width: 0;
  }
</style>

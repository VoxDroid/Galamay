<script lang="ts">
  // Is the browser connected, on which port, is it paired, and what to do
  // next if not. Tasks that run now are listed under the chat each came
  // from, with the task list the AI keeps for that chat, so two chats on two
  // sites working at once stay apart.
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import type { ChatLabel } from '../lib/types.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import Chip from '../lib/components/Chip.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import TodoListView from '../lib/components/TodoListView.svelte';
  import InstructionUseView from '../lib/components/InstructionUseView.svelte';
  import LiveLine from '../lib/components/LiveLine.svelte';
  import SiteCheck from '../lib/components/SiteCheck.svelte';
  import SelfCheck from '../lib/components/SelfCheck.svelte';
  import ChatAccessBlock from './ChatAccessBlock.svelte';
  import { groupByChat, instructionUseFor, todoListFor } from '../lib/chat.ts';
  import { SITE_MODE_WORDS, TASK_LOOK, browserText, originText, when } from '../lib/text.ts';
  import { hasArm } from '../lib/look.ts';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import { onMount } from 'svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app, go }: { app: AppState; go: (s: Screen) => void } = $props();

  // Which mode a chat's site is in (Chat or Task), from what the page reported.
  onMount(() => {
    void app.loadSites();
  });

  function modeWord(tab: number | null): string | null {
    const mode = app.chatOf(tab)?.mode;
    return mode ? SITE_MODE_WORDS[mode] : null;
  }

  /** The model a chat uses now, as its page shows it; the task's own record when the tab is gone. */
  function modelOf(tab: number | null, chat: ChatLabel | null): string | null {
    return app.chatOf(tab)?.chat.model ?? chat?.model ?? null;
  }

  const s = $derived(app.status);
  const paired = $derived(s?.paired_origin != null);
  const connected = $derived(s?.connected === true);
  const folders = $derived(app.scopes.length);
  const live = $derived(app.history.filter((h) => h.live));
  const liveChats = $derived(groupByChat(live));
  const pairedName = $derived(s?.paired?.name ?? null);
  const pairedBrowser = $derived(browserText(s?.paired?.client));
  /** The paired browser's name alone, for a sentence. */
  const browserName = $derived(browserText(s?.paired?.client ? { browser: s.paired.client.browser } : null));
  const otherBrowser = $derived(s?.other_browser ?? null);

  const waiting = $derived(app.waitingCount + app.pendingPlans.length);
  const lately = $derived(app.history.filter((h) => !h.live).slice(0, 3));

  const headline = $derived.by(() => {
    if (waiting > 0) return trn(waiting, 'One question for you', '{n} questions for you');
    if (app.engine.state !== 'running' || !s) return tr('Galamay is starting.');
    if (!paired) return tr('Pair your browser to begin.');
    if (!connected) return browserName ? tr('Paired, but {browser} is not connected.', { browser: browserName }) : tr('Paired, but your browser is not connected.');
    if (folders === 0) return tr('Connected. Now grant a folder.');
    return tr('All clear');
  });

  const lead = $derived.by(() => {
    if (waiting > 0) return tr('Nothing changes until you answer.');
    if (app.engine.state !== 'running' || !s) return tr('This takes a moment.');
    if (!paired)
      return tr('Galamay turns web AI chats like ChatGPT and Gemini into agents on this computer. They can edit your files, run commands and use other programs, and Galamay asks you first. Start by connecting its browser extension to this app.');
    if (!connected && otherBrowser === 'firefox')
      return browserName
        ? tr('Firefox tried to connect, but Galamay works with one browser at a time and is paired with {browser}. To use the other browser, unpair under Settings, Browser, then pair it there.', { browser: browserName })
        : tr('Firefox tried to connect, but Galamay works with one browser at a time and is paired with another one. To use the other browser, unpair under Settings, Browser, then pair it there.');
    if (!connected && otherBrowser)
      return browserName
        ? tr('A Chrome, Edge or Brave browser tried to connect, but Galamay works with one browser at a time and is paired with {browser}. To use the other browser, unpair under Settings, Browser, then pair it there.', { browser: browserName })
        : tr('A Chrome, Edge or Brave browser tried to connect, but Galamay works with one browser at a time and is paired with another one. To use the other browser, unpair under Settings, Browser, then pair it there.');
    if (!connected)
      return browserName
        ? tr('Open {browser} with the Galamay extension. It connects on its own within a few seconds. If it does not, open the Galamay side panel in the browser.', { browser: browserName })
        : tr('Open the browser with the Galamay extension. It connects on its own within a few seconds. If it does not, open the Galamay side panel in the browser.');
    if (folders === 0)
      return tr('Galamay can only work inside folders you grant. Until you grant one, a chat can ask but nothing on this computer can be read or changed.');
    return tr('Galamay is connected and nothing is waiting for you.');
  });

  /** Set up, and nothing was asked yet: the first run. */
  const firstRun = $derived(paired && connected && folders > 0 && app.history.length === 0);

  const FIRST_ASK = tr('List what is in my folder and tell me what each file is.');
  let stopError = $state<string | null>(null);
</script>

<section aria-labelledby="status-title" class="screen">
  <div class="hero" class:arm={hasArm(app.look)} data-hero>
    <h1 id="status-title" class="display d3" data-testid="status-headline" data-clear>{headline}</h1>
    <p class="lg lead" data-clear>{lead}</p>
    {#if waiting > 0}
      <div><button type="button" class="btn btn-ink big" data-testid="read-it" onclick={() => go('approvals')}>{waiting === 1 ? tr('Read it') : tr('Read them')}</button></div>
    {/if}
  </div>

  {#if app.update.state === 'available'}
    {@const newer = app.update.version}
    <div class="update" data-testid="update-note">
      <p><span class="strong"><Tr text={'Galamay {release} is out.'}>{#snippet release()}<SafeText value={newer} max={40} oneLine />{/snippet}</Tr></span> <span class="muted">{tr('You have {appVersion}.', { appVersion: app.appVersion })}</span></p>
      <button type="button" class="btn btn-outline" onclick={() => go('about')}>{tr('See what is new')}</button>
    </div>
  {/if}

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

  {#if s && (!paired || !connected || folders === 0)}
    <ol class="steps">
      <li data-done={paired}>
        <span class="n strong">1</span>
        <div>
          <p class="strong">{tr('Pair the browser extension')}</p>
          {#if paired}
            <p class="muted sm">{tr('Done.')}</p>
          {:else}
            <p class="muted sm">{tr('The next page says where to get the extension, and shows a six-digit code to type into it.')}</p>
            <button type="button" class="btn btn-ink step-btn" onclick={() => go('pairing')}>{tr('Go to pairing')}</button>
          {/if}
        </div>
      </li>
      <li data-done={connected}>
        <span class="n strong">2</span>
        <div>
          <p class="strong">{tr('Keep the browser open')}</p>
          <p class="muted sm">{connected ? tr('Done. The extension is connected.') : tr('The extension connects by itself while the browser is open.')}</p>
        </div>
      </li>
      <li data-done={folders > 0}>
        <span class="n strong">3</span>
        <div>
          <p class="strong">{tr('Grant a folder')}</p>
          {#if folders > 0}
            <p class="muted sm">{trn(folders, 'Done. {n} folder granted.', 'Done. {n} folders granted.')}</p>
          {:else}
            <p class="muted sm">{tr('Choose the folders an AI may work in, read only or read and write.')}</p>
            <button type="button" class="btn btn-ink step-btn" onclick={() => go('folders')}>{tr('Go to folders')}</button>
          {/if}
        </div>
      </li>
    </ol>
  {/if}

  {#snippet details()}
  {#if s}
    <details class="more" data-testid="connection-details">
    <summary class="strong">{tr('Connection details')}</summary>
    <dl class="facts">
      <div>
        <dt class="muted">{tr('Browser extension')}</dt>
        <dd>
          {#if connected}
            <span class="on strong"><Glyph name="connected" size={16} />{` ${tr('Connected')}`}</span>
            {#if s.ext_version}{@const extension = s.ext_version}<span class="muted sm"><Tr text={'version {number}'}>{#snippet number()}<SafeText value={extension} max={40} oneLine />{/snippet}</Tr></span>{/if}
          {:else}
            <span class="off strong"><Glyph name="disconnected" size={16} />{` ${tr('Not connected')}`}</span>
          {/if}
        </dd>
      </div>
      <div>
        <dt class="muted">{tr('Pairing')}</dt>
        <dd>
          {#if s.paired_origin}
            {#if pairedName}
              {@const known = pairedName}
              <span data-testid="status-paired-with"><Tr text={'Paired with {name}'}>{#snippet name()}<span class="strong"><SafeText value={known} max={60} oneLine /></span>{/snippet}</Tr></span>
              {#if pairedBrowser}<span class="muted sm">{pairedBrowser}</span>{/if}
            {:else if pairedBrowser}
              <span data-testid="status-paired-with">{tr('Paired with the extension in {pairedBrowser}', { pairedBrowser })}</span>
            {:else}
              <span data-testid="status-paired-with">{tr('Paired with the extension')}</span>
            {/if}
            <span class="mono untrusted-path faint id">{originText(s.paired_origin)}</span>
          {:else}
            <span>{tr('Not paired')}</span>
          {/if}
        </dd>
      </div>
      <div>
        <dt class="muted">{tr('Port')}</dt>
        <dd>
          <span class="mono" data-testid="port">{s.port}</span>
          <span class="muted sm">{tr('The extension looks for Galamay on ports 47615 to 47624 on this computer only.')}</span>
        </dd>
      </div>
      <div>
        <dt class="muted">{tr('Folders')}</dt>
        <dd>{folders === 0 ? tr('None granted yet') : trn(folders, '{n} folder granted', '{n} folders granted')}</dd>
      </div>
      <div>
        <dt class="muted">{tr('Data folder')}</dt>
        <dd><PathText value={app.dataDir} raw /></dd>
      </div>
    </dl>
    {#if !firstRun}<div class="check"><SelfCheck {app} {go} /></div>{/if}
    </details>
  {/if}
  {/snippet}

  {#if live.length > 0}
    <h2 class="display d1 sub">{tr('Running now')}</h2>
    {#if stopError}<Alert kind="failed" text={say(stopError)} ondismiss={() => (stopError = null)} />{/if}
    {#if liveChats.length > 1}
      <p class="muted sm" data-testid="live-chats-count">{tr('{length} chats are working at the same time. Each is listed with its own tasks.', { length: String(liveChats.length) })}</p>
    {/if}
    <ul class="chats">
      {#each liveChats as g (g.key)}
        {@const todo = todoListFor(app.todoLists, g.chat)}
        {@const uses = instructionUseFor(app.instructionUses, g.chat)}
        {@const model = modelOf(g.tab, g.chat)}
        <li class="chat-group" data-testid="live-chat">
          <h3 class="chat-head">
            <ChatName chat={g.chat} tab={g.tab} />
            {#if modeWord(g.tab)}<span class="mode xs muted" data-testid="chat-mode">{modeWord(g.tab)}</span>{/if}
            {#if model}<span class="mode xs muted" data-testid="chat-model">{tr('Model: {model}', { model })}</span>{/if}
          </h3>
          <SiteCheck {app} tab={g.tab} place="status" />
          <ul class="live">
            {#each g.rows as t (t.task)}
              <li class="card" data-testid="live-task" data-palette={TASK_LOOK[t.state].palette}>
                <div class="live-row">
                  <p class="goal">
                    {#if t.goal}<SafeText value={t.goal} max={160} oneLine />{:else}<span class="muted">{tr('No request was recorded')}</span>{/if}
                  </p>
                  <Chip look={TASK_LOOK[t.state]} />
                </div>
                <LiveLine {app} row={t} />
                <div class="live-actions">
                  <button
                    type="button"
                    class="btn btn-outline"
                    disabled={app.busy.has(`stop:${t.task}`)}
                    onclick={async () => {
                      const r = await app.stopTask(t.task);
                      stopError = r.ok ? null : r.error.message;
                    }}><Glyph name="stop" size={16} /> {tr('Stop this task')}</button
                  >
                </div>
              </li>
            {/each}
          </ul>
          {#if todo}<TodoListView list={todo} />{/if}
          {#if uses}<InstructionUseView use={uses} />{/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if lately.length > 0}
    <div>
      <h2 class="display d1">{tr('Lately')}</h2>
      <ul class="lately" data-testid="lately">
        {#each lately as h (h.task)}
          <li>
            <button type="button" class="row-btn late" onclick={() => go('history')}>
              <span class="late-words">
                {#if h.goal}<span class="one"><SafeText value={h.goal} max={90} oneLine /></span>{:else}<span class="muted">{tr('No request was recorded')}</span>{/if}
                <span class="muted sm">{when(h.started_at)}</span>
              </span>
              <Chip look={TASK_LOOK[h.state]} />
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}

  {#if firstRun}
    <div class="try">
      <h2 class="display d1">{tr('Is everything working?')}</h2>
      <SelfCheck {app} {go} auto />
    </div>
    <div class="try" data-testid="try-it">
      <h2 class="display d1">{tr('Try it')}</h2>
      <p>{tr('Open a chat on one of the sites and ask, for example:')} <q>{FIRST_ASK}</q></p>
      <div class="try-actions">
        <button type="button" class="btn btn-ink" onclick={() => go('pairing')}>{tr('Open a chat')}</button>
        <CopyButton text={FIRST_ASK} what={tr('Copy the example')} />
      </div>
    </div>
  {/if}

  <ChatAccessBlock {app} />
  {@render details()}

  <div class="how"><button type="button" class="text-btn" data-testid="how-to" onclick={() => go('help')}>{tr('How to use Galamay')}</button></div>
  <p class="faint xs version">{tr('Galamay {appVersion}', { appVersion: app.appVersion })}</p>
</section>

<style>
  .update {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-3) var(--gm-space-5);
    max-width: 760px;
    padding: var(--gm-space-3) var(--gm-space-4);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-md);
  }

  .screen {
    display: grid;
    gap: var(--gm-space-5);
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

  .check {
    margin-top: var(--gm-space-5);
  }

  .try {
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
  }

  .try-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-4);
  }

  .lately {
    list-style: none;
    margin: var(--gm-space-3) 0 0;
    padding: 0;
  }

  .lately li {
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .late {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-5);
    /* The words stay in line with the heading; the hover colour reaches past them. */
    width: calc(100% + 2 * var(--gm-space-3));
    margin: 0 calc(-1 * var(--gm-space-3));
    padding: var(--gm-space-4) var(--gm-space-3);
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

  .late-words {
    display: grid;
    min-width: 0;
  }

  /* Its words begin where those of "Connection details" do. */
  .how {
    margin-left: calc(-1 * var(--gm-space-1));
  }

  .more > summary {
    display: flex;
    align-items: center;
    min-height: var(--gm-hit-min);
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  .steps {
    list-style: none;
    margin: var(--gm-space-3) 0 0;
    padding: 0;
    display: grid;
    gap: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .steps li {
    display: grid;
    grid-template-columns: 32px 1fr;
    gap: var(--gm-space-4);
    padding: var(--gm-space-4) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  .steps li[data-done='true'] .strong {
    color: var(--gm-text-muted);
  }

  .n {
    font-family: var(--gm-font-mono);
    font-size: var(--gm-size-lg);
    color: var(--gm-text-muted);
  }

  .step-btn {
    margin-top: var(--gm-space-3);
  }

  .facts {
    margin: var(--gm-space-4) 0 0;
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .facts > div {
    display: grid;
    grid-template-columns: 160px minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  dt {
    margin: 0;
  }

  dd {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
    min-width: 0;
  }

  .on {
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: var(--gm-space-2);
    color: var(--gm-status-done-fg);
  }

  .off {
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: var(--gm-space-2);
    color: var(--gm-text-muted);
  }

  .id {
    font-size: var(--gm-size-sm);
  }

  .sub {
    margin-top: var(--gm-space-5);
  }

  .chats {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-5);
  }

  .chat-group {
    display: grid;
    gap: var(--gm-space-3);
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
    min-width: 0;
  }

  .chat-head {
    margin: 0;
    font-size: var(--gm-size-md);
    font-weight: var(--gm-weight-regular);
    min-width: 0;
  }

  .mode {
    margin-left: var(--gm-space-2);
  }

  .live,
  .notices {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  .live > li {
    display: grid;
    gap: var(--gm-space-3);
  }

  .live-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--gm-space-4);
  }

  .goal {
    min-width: 0;
  }

  .notices li {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-sm);
  }

  .notices p {
    min-width: 0;
  }

  .version {
    margin-top: var(--gm-space-6);
  }
</style>

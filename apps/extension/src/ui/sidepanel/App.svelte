<script lang="ts">
  // The side panel, from the top: a slim header; the connection line only when
  // the app is not there; the work (the task, or what stands in its way); and
  // one quiet footer line. What is set once is in the settings view, opened by
  // the one button in the header. While the browser is not paired there is
  // only the header, the line and "Pair with the app".
  import { onMount, tick } from 'svelte';
  import type { ApprovalMode, CallPreview, PathStyle, Remember } from '../../shared/protocol.ts';
  import { EARLIER_TASKS_SHOWN, newerFirst, taskActive, type BgToPanel, type Mode, type Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { adapterStateText, filesNoteText, linkNeedsPairing, noticeAlertKind, pageNoteText, pageProblemText, PROBE_PROBLEM_TEXT, taskStateText, updateNoteText } from '../lib/text.ts';
  import { setPathStyle } from '../lib/visible.ts';
  import { keepUnchanged } from '../lib/snapshot.ts';
  import Alert from '../components/Alert.svelte';
  import PageFileNotice from '../components/PageFileNotice.svelte';
  import { claimsAgain } from '../lib/attach-page.ts';
  import { onChatSite } from '../../shared/attach-page.ts';
  import Glyph from '../components/Glyph.svelte';
  import ModeLine from '../components/ModeLine.svelte';
  import NoChat from '../components/NoChat.svelte';
  import SettingsView from '../components/SettingsView.svelte';
  import UseHere from '../components/UseHere.svelte';
  import ChatLimitsLine from '../components/ChatLimitsLine.svelte';
  import EarlierTasks from '../components/EarlierTasks.svelte';
  import LinkStatusLine from '../components/LinkStatusLine.svelte';
  import Mark from '../components/Mark.svelte';
  import ProcessesStrip from '../components/ProcessesStrip.svelte';
  import InfoView from '../components/InfoView.svelte';
  import Switches from '../components/Switches.svelte';
  import TaskPanel from '../components/TaskPanel.svelte';
  import PromptList from '../components/PromptList.svelte';
  import { SvelteMap, SvelteSet } from 'svelte/reactivity';
  import AttachPage from '../components/AttachPage.svelte';
  import { ATTACH_LOST, browserPages } from '../lib/attach-page.ts';
  import SiteAccess from '../components/SiteAccess.svelte';
  import { tr, trn } from '../../generated/i18n/tr.ts';

  /** A panel opened for one tab carries `?tab=<id>`; the global panel follows the active tab. */

  const fixedTab = ((): number | null => {
    const raw = new URLSearchParams(location.search).get('tab');
    return raw !== null && /^\d{1,10}$/.test(raw) ? Number(raw) : null;
  })();

  // Replaced whole with each message, never changed in place; steps that did not change keep their object.
  let snapshot = $state.raw<Snapshot | null>(null);
  let activeTab = $state<number | null>(fixedTab);
  /**
   * Why the last thing asked here was not done, with where the task stood
   * then: it goes once the task moves on (another state, another offer, or
   * another task), so it never outlives what it was about.
   */
  let notice = $state<{ text: string; note: boolean; at: string } | null>(null);
  let bg: BackgroundLink | null = null;

  /** Settings, About or Help, shown in place of the panel's content until Back. */
  let view = $state<'main' | 'settings' | 'about' | 'help'>('main');
  let more = $state<HTMLButtonElement | null>(null);
  /** The address of the tab shown, where the browser gives it (the chat sites), and whether it has loaded. */
  let address = $state<{ url: string; loading: boolean } | null>(null);
  const tabInfo = $derived(snapshot?.tabs.find((t) => t.tab === activeTab) ?? null);
  /** The tab's tasks, newest first: the newest is shown, a few before it are listed under "Earlier in this tab". */
  // The background sends each tab's latest task, then its earlier ones (src/background/state.ts, panelTasks).
  const tabTasks = $derived(
    snapshot?.tasks.filter((t) => t.tab === activeTab).sort(newerFirst) ?? [],
  );
  const task = $derived(tabTasks[0] ?? null);
  const earlier = $derived(tabTasks.slice(1, 1 + EARLIER_TASKS_SHOWN));
  const connected = $derived(snapshot?.link.kind === 'connected');
  const unpaired = $derived(snapshot !== null && linkNeedsPairing(snapshot.link));
  const chatMatches = browserPages.chatMatches();
  /**
   * A chat site is open in the tab and Galamay never heard from it: it was
   * opened before Galamay was installed. A page Galamay knows that has gone
   * keeps its task, its Stop and its question in view instead.
   */
  const reloadNeeded = $derived.by(() => {
    if (tabInfo !== null || address === null || address.loading) return false;
    return onChatSite(new URL(address.url), chatMatches);
  });
  /** What is said about the tab shown, and about no tab in particular, newest first. */
  const noticesOf = (s: Snapshot) => s.notices.filter((n) => n.tab === null || n.tab === activeTab).reverse();
  /** The tab shows a chat page Galamay can work in: the "Use Galamay in this chat" button is offered only there. */
  const chatPage = $derived(tabInfo !== null && tabInfo.live && !tabInfo.problems.includes('off_route') ? { inUse: tabInfo.inUse } : null);

  const filesNoteOf = (s: Snapshot) => filesNoteText(s.appSettings, s.providers.find((p) => p.id === tabInfo?.provider) ?? null);

  /** Where Galamay works, in the footer's words. */
  function worksIn(s: Snapshot): string {
    if (s.settings.mode === 'off') return tr('Galamay is off');
    if (tabInfo !== null && s.settings.offSites.includes(tabInfo.provider)) return tr('Off on {name}', { name: tabInfo.providerName });
    return s.settings.mode === 'ask' ? tr('Only when I ask') : tr('Works in every chat');
  }

  async function back(): Promise<void> {
    view = view === 'settings' ? 'main' : 'settings';
    await tick();
    if (view === 'main') more?.focus();
  }

  function onKey(e: KeyboardEvent): void {
    if (e.key !== 'Escape' || e.defaultPrevented || view === 'main') return;
    e.preventDefault();
    void back();
  }

  /** Paths are drawn with the app's separators; everything that shows one is drawn again when that changes. */
  function withPathStyle(style: PathStyle): PathStyle {
    setPathStyle(style);
    return style;
  }

  /** Where the shown task stands: its id, its state and the calls it offers. */
  function standing(): string {
    const t = task;
    return t ? JSON.stringify([t.task, t.state, t.gone === true, (t.approval?.calls ?? []).map((c) => c.call_id)]) : '';
  }

  function onMessage(m: BgToPanel): void {
    if (m.k === 'snapshot') {
      snapshot = keepUnchanged(snapshot, m.snapshot);
      if (notice && notice.at !== standing()) notice = null;
    } else if (m.k === 'refused') notice = { text: m.why, note: m.note === true, at: standing() };
    else if (m.k === 'attach_result') attachAnswered(m.req, m.error);
  }

  async function followActiveTab(): Promise<void> {
    const tab = fixedTab !== null ? await chrome.tabs.get(fixedTab).catch(() => undefined) : (await chrome.tabs.query({ active: true, currentWindow: true }))[0];
    const next = fixedTab ?? tab?.id ?? null;
    // What was not done was about the tab left.
    if (next !== activeTab) notice = null;
    activeTab = next;
    address = tab?.url ? { url: tab.url, loading: tab.status === 'loading' } : null;
  }

  onMount(() => {
    bg = connectBackground(onMessage, attachLost, () => claimsAgain(claimed));
    void followActiveTab();
    const onActivated = (): void => void followActiveTab();
    const onUpdated = (id: number): void => {
      if (id === activeTab) void followActiveTab();
    };
    if (fixedTab === null) {
      chrome.tabs.onActivated.addListener(onActivated);
      chrome.windows.onFocusChanged.addListener(onActivated);
    }
    chrome.tabs.onUpdated.addListener(onUpdated);
    return () => {
      bg?.close();
      chrome.tabs.onUpdated.removeListener(onUpdated);
      if (fixedTab === null) {
        chrome.tabs.onActivated.removeListener(onActivated);
        chrome.windows.onFocusChanged.removeListener(onActivated);
      }
    };
  });

  function decide(taskId: string, calls: CallPreview[], allow: boolean, remember: Remember): void {
    notice = null;
    bg?.post({ k: 'decision', task: taskId, calls: calls.map((c) => ({ call_id: c.call_id, preview: c.preview })), allow, remember });
  }

  function stop(): void {
    if (task) bg?.post({ k: 'stop', task: task.task });
  }

  function undo(taskId: string): void {
    notice = null;
    bg?.post({ k: 'undo', task: taskId });
  }

  function setMode(mode: Mode): void {
    bg?.post({ k: 'mode', mode });
  }

  function setSwitch(on: boolean, provider: string): void {
    bg?.post({ k: 'switch', on, provider });
  }

  function use(on: boolean): void {
    if (activeTab !== null) bg?.post({ k: 'use', tab: activeTab, on });
  }

  function again(): void {
    if (activeTab !== null) bg?.post({ k: 'again', tab: activeTab });
  }

  /** "Attach a page" requests waiting for the background, by number. */
  const attaching = new SvelteMap<number, (error: string | null) => void>();
  let attachReq = 0;

  function sendPages(tab: number, name: string, text: string): Promise<string | null> {
    return new Promise((resolve) => {
      const req = ++attachReq;
      attaching.set(req, resolve);
      // The connection is there from the start of the page, before anything can be attached.
      bg?.post({ k: 'attach_page', req, tab, name, text });
    });
  }

  function attachAnswered(req: number, error: string | null): void {
    attaching.get(req)?.(error);
    attaching.delete(req);
  }

  /** The background restarted: it no longer knows what was asked. */
  function attachLost(): void {
    for (const req of [...attaching.keys()]) attachAnswered(req, ATTACH_LOST);
  }

  /** The permission entries "Attach a page" has open in this panel (src/shared/page-access.ts). */
  const claimed = new SvelteSet<string>();

  function claimAccess(id: string, open: boolean): void {
    if (open) claimed.add(id);
    else claimed.delete(id);
    bg?.post({ k: 'page_access', id, open });
  }

  function insertPrompt(name: string): void {
    if (activeTab !== null) bg?.post({ k: 'insert', tab: activeTab, name });
  }

  function lowerMode(mode: ApprovalMode): void {
    bg?.post({ k: 'set_mode', mode });
  }

  function setPacing(ms: number, provider: string): void {
    bg?.post({ k: 'pacing', provider, ms });
  }

  function setCollapse(on: boolean): void {
    bg?.post({ k: 'collapse', on });
  }

  function setSkipCard(on: boolean): void {
    bg?.post({ k: 'skip_card', on });
  }

  function checkAgain(): void {
    if (activeTab !== null) bg?.post({ k: 'probe', tab: activeTab });
  }

  function openPairing(): void {
    void chrome.runtime.openOptionsPage();
  }

  function openSite(url: string): void {
    void chrome.tabs.create({ url });
  }

  function reload(): void {
    if (activeTab !== null) void chrome.tabs.reload(activeTab);
  }
</script>

<svelte:window onkeydown={onKey} />

<main class="panel" data-testid="sidepanel" data-tab={activeTab ?? ''} data-link={snapshot?.link.kind} data-chat={tabInfo === null ? undefined : tabInfo.live ? tabInfo.state : 'closed'} data-site={tabInfo?.provider}>
  <header class="top">
    <Mark size={24} />
    <h1 class="display name">Galamay</h1>
    <span class="spacer"></span>
    <button
      type="button"
      class="more"
      bind:this={more}
      data-testid="open-settings"
      aria-label={tr('Settings')}
      title={tr('Settings')}
      aria-expanded={view !== 'main'}
      onclick={() => (view = view === 'main' ? 'settings' : 'main')}><Glyph name="settings" size={20} /></button
    >
  </header>

  <SiteAccess />

  {#if view === 'about' || view === 'help'}
    <InfoView {view} onback={() => void back()} />
  {:else if view === 'settings'}
    <!-- A task that goes on is not to be forgotten behind the settings: its state, and the way back to it. -->
    {#if task !== null && taskActive(task)}
      <p class="behind sm" data-testid="task-behind" role="status">
        <span class="strong">{taskStateText(task.state)}</span>
        <button type="button" class="text-btn sm" data-testid="show-task" onclick={() => void back()}>{tr('Show the task')}</button>
      </p>
    {/if}
    <SettingsView onback={() => void back()} onpair={openPairing} onhelp={() => (view = 'help')} onabout={() => (view = 'about')}>
      {#if snapshot !== null}
        {@const known = snapshot}
        {#if tabInfo?.model !== undefined}<p class="sm muted" data-testid="chat-model">{`${tabInfo.providerName}. ${tr('Model: {model}', { model: tabInfo.model })}`}</p>{/if}
        {#key activeTab}
          <Switches
            settings={snapshot.settings}
            site={tabInfo ? { id: tabInfo.provider, name: tabInfo.providerName } : null}
            chat={chatPage}
            onmode={setMode}
            onswitch={setSwitch}
            onuse={use}
            oncollapse={setCollapse}
            onskipcard={setSkipCard}
            onagain={again}
            onpacing={setPacing}
          >
            {#snippet more()}
              {@const filesNote = filesNoteOf(known)}
              {#if filesNote !== null}<p class="sm muted" data-testid="files-note">{filesNote}</p>{/if}
            {/snippet}
          </Switches>
        {/key}
      {/if}
    </SettingsView>
  {:else if snapshot === null}
    <p class="sm muted">{tr('Loading.')}</p>
  {:else}
    {#if !connected}
      <LinkStatusLine status={snapshot.link} onPair={openPairing} onRetry={() => bg?.post({ k: 'reconnect' })} />
    {/if}
    {#if snapshot.update !== undefined}
      <div class="tab-notice" data-testid="update-note" data-kind={snapshot.update}>
        <Alert kind="note" text={updateNoteText(snapshot.update)} />
        <button type="button" class="text-btn sm" data-testid="dismiss-update-note" onclick={() => bg?.post({ k: 'update_note_seen' })}>{tr('Dismiss')}</button>
      </div>
    {/if}
    {#if !unpaired}
      {#if notice}
        <Alert kind={notice.note ? 'note' : 'not_done'} text={notice.text} testid="notice" />
      {/if}
      {#if snapshot.lastError}
        <Alert kind="app_error" text={snapshot.lastError} testid="last-error" />
      {/if}
      {#if snapshot.dropped > 0}
        <p class="sm muted" data-testid="dropped">{trn(snapshot.dropped, 'Ignored {n} invalid message from the app.', 'Ignored {n} invalid messages from the app.', { n: String(snapshot.dropped) })}</p>
      {/if}
      {#if !connected && snapshot.waiting > 0}
        <p class="sm muted" data-testid="waiting">
          {trn(snapshot.waiting, '{n} message waits for the app and goes out once it is connected.', '{n} messages wait for the app and go out once it is connected.')}
        </p>
      {/if}
      {#each noticesOf(snapshot) as n (n.id)}
        <div class="tab-notice" data-testid="tab-notice" data-kind={n.kind}>
          <Alert kind={noticeAlertKind(n.kind)} text={n.text} />
          <button type="button" class="text-btn sm" data-testid="dismiss-notice" onclick={() => bg?.post({ k: 'dismiss', id: n.id })}>{tr('Dismiss')}</button>
        </div>
      {/each}

      {#if tabInfo}
        {#if !tabInfo.live || tabInfo.state !== 'ready'}
          <p class="chat sm" data-testid="chat-state" data-state={tabInfo.state}>
            <span class="strong">{tabInfo.providerName}</span>
            <span class="muted">{tabInfo.live ? adapterStateText(tabInfo.state) : tr('Page closed or reloading')}</span>
          </p>
        {/if}
        {#if tabInfo.live && pageProblemText(tabInfo.problems) !== null}
          <p class="sm" data-testid="page-problem">{pageProblemText(tabInfo.problems)}</p>
        {/if}
        {#if tabInfo.live && tabInfo.probeFailed === true && !tabInfo.problems.includes('off_route')}
          <p class="sm muted" data-testid="probe-problem">
            {`${PROBE_PROBLEM_TEXT} `}<button type="button" class="text-btn sm" data-testid="probe-again" onclick={checkAgain}>{tr('Check again')}</button>
          </p>
        {/if}
        {#if tabInfo.pageFile === true}
          {@const tab = tabInfo.tab}
          <PageFileNotice gone={() => bg?.post({ k: 'file_gone', tab })} />
        {/if}
        {#if tabInfo.live}
          {#each tabInfo.notes as note (note)}
            <Alert kind="note" text={pageNoteText(note, tabInfo.providerName)} testid={`page-note-${note}`} />
          {/each}
        {/if}
        {#key activeTab}<UseHere settings={snapshot.settings} site={{ id: tabInfo.provider }} chat={chatPage} {task} onuse={use} />{/key}
      {/if}

      {#if snapshot.providers.length === 0}
        <div class="note" data-testid="no-providers">
          <p>{tr('This build of Galamay supports no chat site.')}</p>
          <p class="sm muted">{tr('It does nothing on any page. Chat sites are added only once their pages have been recorded and tested.')}</p>
        </div>
      {:else if reloadNeeded}
        <div class="note" data-testid="reload-needed">
          <p>{tr('Reload this page to use Galamay here.')}</p>
          <p><button type="button" class="btn btn-ink" data-testid="reload-page" onclick={reload}>{tr('Reload')}</button></p>
        </div>
      {:else if !tabInfo}
        <NoChat sites={snapshot.providers} onopen={openSite} />
      {:else if task}
        {@const tab = tabInfo.tab}
        {@const taskId = task.task}
        {#key withPathStyle(snapshot.pathStyle)}
          <TaskPanel
            {task}
            {connected}
            session={snapshot.session}
            decide={(calls: CallPreview[], allow: boolean, remember: Remember) => decide(task.task, calls, allow, remember)}
            {stop}
            undo={() => undo(task.task)}
            stopCall={(callId: string) => bg?.post({ k: 'stop_call', task: task.task, callId })}
            activity={tabInfo.activity}
            sendNow={() => bg?.post({ k: 'send_now', tab })}
            resume={() => bg?.post({ k: 'continue', task: taskId })}
            processes={tabInfo.processes}
            processNote={tabInfo.processNote}
            stopping={tabInfo.stopping}
            stopProcess={(process: string) => bg?.post({ k: 'stop_process', tab, process })}
          />
          <EarlierTasks tasks={earlier} {connected} {undo} />
        {/key}
      {:else}
        {@const tab = tabInfo.tab}
        <!-- With the app away there is nothing to ask for yet: the line above says what to do. -->
        {#if connected}<p class="sm muted" data-testid="no-task">{tr('No task in this tab yet. Ask the AI for something that needs your files.')}</p>{/if}
        {#if tabInfo.processes}
          <ProcessesStrip processes={tabInfo.processes} note={tabInfo.processNote} stopping={tabInfo.stopping} {connected} stop={(process: string) => bg?.post({ k: 'stop_process', tab, process })} />
        {/if}
      {/if}

      {#if tabInfo?.limits}<ChatLimitsLine limits={tabInfo.limits} />{/if}
      <!-- Here and not in the settings: a prompt that could not be put in is said above. -->
      {#if chatPage !== null && snapshot.prompts.length > 0}<PromptList prompts={snapshot.prompts} oninsert={insertPrompt} />{/if}

      <footer class="foot" data-testid="footer">
        <button type="button" class="text-btn sm" data-testid="works-in" onclick={() => (view = 'settings')}>{worksIn(snapshot)}</button>
        <ModeLine
          mode={snapshot.approvalMode}
          pending={snapshot.modePending}
          note={snapshot.modeNote}
          canChange={connected && snapshot.session !== null}
          onlower={lowerMode}
        />
        {#if chatPage !== null && tabInfo}
          {@const tab = tabInfo.tab}
          {@const provider = snapshot.providers.find((p) => p.id === tabInfo.provider)}
          {#key tab}
            <AttachPage
              quiet
              site={tabInfo.providerName}
              noWay={provider?.attach === 'none'}
              send={(name: string, text: string) => sendPages(tab, name, text)}
              claim={claimAccess}
            />
          {/key}
        {/if}
      </footer>
    {/if}
  {/if}
</main>

<style>
  .panel {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-5);
    min-width: 0;
  }

  .top {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    margin: calc(-1 * var(--gm-space-2)) 0;
  }

  .spacer {
    flex: 1;
  }

  /* A slim header: the name in the display face at its smallest size. */
  .name {
    font-size: var(--gm-size-lg);
    line-height: var(--gm-leading-lg);
  }

  .more {
    display: inline-grid;
    place-items: center;
    width: var(--gm-hit-min);
    height: var(--gm-hit-min);
    padding: 0;
    border: 0;
    border-radius: var(--gm-radius-sm);
    background: none;
    color: var(--gm-text);
    cursor: pointer;
  }

  .more:hover,
  .more[aria-expanded='true'] {
    background: var(--gm-sunk);
  }

  .more:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--gm-space-4);
    padding-top: var(--gm-space-2);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .note {
    display: grid;
    gap: var(--gm-space-2);
    padding: var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-md);
  }

  .tab-notice {
    display: grid;
    gap: var(--gm-space-1);
    justify-items: start;
  }

  .chat,
  .behind {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2) var(--gm-space-3);
  }

  .behind {
    align-items: baseline;
  }
</style>

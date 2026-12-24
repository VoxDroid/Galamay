<script lang="ts">
  import { onMount } from 'svelte';
  import type { ApprovalMode, CallPreview, PathStyle, Remember } from '../../shared/protocol.ts';
  import { EARLIER_TASKS_SHOWN, newerFirst, type BgToPanel, type Mode, type Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { adapterStateText, filesNoteText, linkNeedsPairing, noticeAlertKind, pageNoteText, pageProblemText, PROBE_PROBLEM_TEXT } from '../lib/text.ts';
  import { setPathStyle } from '../lib/visible.ts';
  import { keepUnchanged } from '../lib/snapshot.ts';
  import Alert from '../components/Alert.svelte';
  import PageFileNotice from '../components/PageFileNotice.svelte';
  import { claimsAgain } from '../lib/attach-page.ts';
  import ApprovalModeRow from '../components/ApprovalModeRow.svelte';
  import ChatLimitsLine from '../components/ChatLimitsLine.svelte';
  import EarlierTasks from '../components/EarlierTasks.svelte';
  import LinkStatusLine from '../components/LinkStatusLine.svelte';
  import Mark from '../components/Mark.svelte';
  import ProcessesStrip from '../components/ProcessesStrip.svelte';
  import InfoView from '../components/InfoView.svelte';
  import Switches from '../components/Switches.svelte';
  import TaskPanel from '../components/TaskPanel.svelte';
  import ActivityLine from '../components/ActivityLine.svelte';
  import PromptList from '../components/PromptList.svelte';
  import { SvelteMap, SvelteSet } from 'svelte/reactivity';
  import AttachPage from '../components/AttachPage.svelte';
  import { ATTACH_LOST } from '../lib/attach-page.ts';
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

  /** About or Help, shown in place of the panel's content until Back. */
  let info = $state<'about' | 'help' | null>(null);
  const tabInfo = $derived(snapshot?.tabs.find((t) => t.tab === activeTab) ?? null);
  /** The tab's tasks, newest first: the newest is shown, a few before it are listed under "Earlier in this tab". */
  // The background sends each tab's latest task, then its earlier ones (src/background/state.ts, panelTasks).
  const tabTasks = $derived(
    snapshot?.tasks.filter((t) => t.tab === activeTab).sort(newerFirst) ?? [],
  );
  const task = $derived(tabTasks[0] ?? null);
  const earlier = $derived(tabTasks.slice(1, 1 + EARLIER_TASKS_SHOWN));
  const connected = $derived(snapshot?.link.kind === 'connected');
  /** What is said about the tab shown, and about no tab in particular, newest first. */
  const noticesOf = (s: Snapshot) => s.notices.filter((n) => n.tab === null || n.tab === activeTab).reverse();
  /** The tab shows a chat page Galamay can work in: the "Use Galamay in this chat" button is offered only there. */
  const chatPage = $derived(tabInfo !== null && tabInfo.live && !tabInfo.problems.includes('off_route') ? { inUse: tabInfo.inUse } : null);

  const filesNoteOf = (s: Snapshot) => filesNoteText(s.appSettings, s.providers.find((p) => p.id === tabInfo?.provider) ?? null);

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
    if (fixedTab !== null) return;
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    const next = tab?.id ?? null;
    // What was not done was about the tab left.
    if (next !== activeTab) notice = null;
    activeTab = next;
  }

  onMount(() => {
    bg = connectBackground(onMessage, attachLost, () => claimsAgain(claimed));
    void followActiveTab();
    const onActivated = (): void => void followActiveTab();
    const onUpdated = (): void => void followActiveTab();
    if (fixedTab === null) {
      chrome.tabs.onActivated.addListener(onActivated);
      chrome.windows.onFocusChanged.addListener(onUpdated);
    }
    return () => {
      bg?.close();
      if (fixedTab === null) {
        chrome.tabs.onActivated.removeListener(onActivated);
        chrome.windows.onFocusChanged.removeListener(onUpdated);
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
</script>

<main class="panel" data-testid="sidepanel" data-tab={activeTab ?? ''}>
  <header class="top">
    <Mark size={24} />
    <h1 class="display d1">Galamay</h1>
    <div class="links">
      <!-- Pairing again, or with another app, should not depend on the link being down. While the
           status line below offers "Pair with the app", that is the one Pairing control shown. -->
      {#if snapshot === null || !linkNeedsPairing(snapshot.link)}
        <button type="button" class="text-btn sm" data-testid="open-pairing" onclick={openPairing}>{tr('Pairing')}</button>
      {/if}
      <button type="button" class="text-btn sm" data-testid="open-help" onclick={() => (info = 'help')}>{tr('Help')}</button>
      <button type="button" class="text-btn sm" data-testid="open-about" onclick={() => (info = 'about')}>{tr('About')}</button>
    </div>
  </header>

  <SiteAccess />

  {#if info !== null}
    <InfoView view={info} onback={() => (info = null)} />
  {:else if snapshot === null}
    <p class="sm muted">{tr('Loading.')}</p>
  {:else}
    <LinkStatusLine status={snapshot.link} onPair={openPairing} onRetry={() => bg?.post({ k: 'reconnect' })} />
    {#if tabInfo}
      <p class="chat sm" data-testid="chat-state" data-state={tabInfo.state}>
        <span class="strong">{tabInfo.providerName}</span>
        <span class="muted">{tabInfo.live ? adapterStateText(tabInfo.state) : tr('Page closed or reloading')}</span>
        {#if tabInfo.model !== undefined}<span class="muted" data-testid="chat-model">{tr('Model: {model}', { model: tabInfo.model })}</span>{/if}
      </p>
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
    {/if}
    {#key activeTab}
    {@const known = snapshot}
    <Switches
      settings={snapshot.settings}
      site={tabInfo ? { id: tabInfo.provider, name: tabInfo.providerName } : null}
      chat={chatPage}
      {task}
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
    {#if tabInfo?.limits}<ChatLimitsLine limits={tabInfo.limits} />{/if}
    <ApprovalModeRow
      mode={snapshot.approvalMode}
      pending={snapshot.modePending}
      note={snapshot.modeNote}
      canChange={connected && snapshot.session !== null}
      onlower={lowerMode}
    />
    {#if chatPage !== null && snapshot.prompts.length > 0}<PromptList prompts={snapshot.prompts} oninsert={insertPrompt} />{/if}
    {#if chatPage !== null && tabInfo}
      {@const tab = tabInfo.tab}
      {@const provider = snapshot.providers.find((p) => p.id === tabInfo.provider)}
      {#key tab}
        <AttachPage
          site={tabInfo.providerName}
          noWay={provider?.attach === 'none'}
          send={(name: string, text: string) => sendPages(tab, name, text)}
          claim={claimAccess}
        />
      {/key}
    {/if}

    <hr class="hair" />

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

    {#if snapshot.providers.length === 0}
      <div class="note" data-testid="no-providers">
        <p>{tr('This build of Galamay supports no chat site.')}</p>
        <p class="sm muted">{tr('It does nothing on any page. Chat sites are added only once their pages have been recorded and tested.')}</p>
      </div>
    {:else if !tabInfo}
      <div class="note" data-testid="not-a-chat">
        <p>{tr('Open a supported chat page to use Galamay here.')}</p>
        <p class="sm muted">{tr('Supported: {sites}.', { sites: snapshot.providers.map((p) => p.name).join(', ') })}</p>
      </div>
    {:else}
      {#if tabInfo.activity}
        {@const tab = tabInfo.tab}
        {@const taskId = task?.task ?? null}
        <ActivityLine
          activity={tabInfo.activity}
          sendNow={() => bg?.post({ k: 'send_now', tab })}
          resume={() => {
            if (taskId !== null) bg?.post({ k: 'continue', task: taskId });
          }}
        />
      {/if}
      {#if task}
        {#key withPathStyle(snapshot.pathStyle)}
          <TaskPanel
            {task}
            {connected}
            session={snapshot.session}
            decide={(calls: CallPreview[], allow: boolean, remember: Remember) => decide(task.task, calls, allow, remember)}
            {stop}
            undo={() => undo(task.task)}
            stopCall={(callId: string) => bg?.post({ k: 'stop_call', task: task.task, callId })}
          />
          <EarlierTasks tasks={earlier} {connected} {undo} />
        {/key}
      {:else}
        <p class="sm muted" data-testid="no-task">{tr('No task in this tab yet. Ask the AI for something that needs your files.')}</p>
      {/if}
      {#if tabInfo.processes}<ProcessesStrip processes={tabInfo.processes} />{/if}
    {/if}
  {/if}
</main>

<style>
  .panel {
    display: grid;
    gap: var(--gm-space-5);
    padding: var(--gm-space-5);
    min-width: 0;
  }

  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--gm-space-3);
  }

  .links {
    display: flex;
    gap: var(--gm-space-3);
    margin-left: auto;
    white-space: nowrap;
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

  .chat {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-2) var(--gm-space-3);
  }
</style>

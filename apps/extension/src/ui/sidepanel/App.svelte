<script lang="ts">
  import { onMount } from 'svelte';
  import type { CallPreview, PathStyle, Remember } from '../../shared/protocol.ts';
  import type { BgToPanel, Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { adapterStateText, noticeAlertKind, pageProblemText, plural } from '../lib/text.ts';
  import { setPathStyle } from '../lib/visible.ts';
  import { keepUnchanged } from '../lib/snapshot.ts';
  import Alert from '../components/Alert.svelte';
  import LinkStatusLine from '../components/LinkStatusLine.svelte';
  import Mark from '../components/Mark.svelte';
  import Switches from '../components/Switches.svelte';
  import TaskPanel from '../components/TaskPanel.svelte';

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

  const tabInfo = $derived(snapshot?.tabs.find((t) => t.tab === activeTab) ?? null);
  const task = $derived(
    snapshot?.tasks.filter((t) => t.tab === activeTab).sort((a, b) => b.updatedAt - a.updatedAt)[0] ?? null,
  );
  const connected = $derived(snapshot?.link.kind === 'connected');
  const notices = $derived((snapshot?.notices ?? []).filter((n) => n.tab === null || n.tab === activeTab).reverse());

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
  }

  async function followActiveTab(): Promise<void> {
    if (fixedTab !== null) return;
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    activeTab = tab?.id ?? null;
  }

  onMount(() => {
    bg = connectBackground(onMessage);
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

  function decide(calls: CallPreview[], allow: boolean, remember: Remember): void {
    if (!task) return;
    notice = null;
    bg?.post({ k: 'decision', task: task.task, calls: calls.map((c) => ({ call_id: c.call_id, preview: c.preview })), allow, remember });
  }

  function stop(): void {
    if (task) bg?.post({ k: 'stop', task: task.task });
  }

  function undo(): void {
    if (task) bg?.post({ k: 'undo', task: task.task });
  }

  function setSwitch(on: boolean, provider?: string): void {
    bg?.post(provider === undefined ? { k: 'switch', on } : { k: 'switch', on, provider });
  }

  function setCollapse(on: boolean): void {
    bg?.post({ k: 'collapse', on });
  }

  function openPairing(): void {
    void chrome.runtime.openOptionsPage();
  }
</script>

<main class="panel" data-testid="sidepanel" data-tab={activeTab ?? ''}>
  <header class="top">
    <Mark size={24} />
    <h1 class="display d1">Galamay</h1>
  </header>

  {#if snapshot === null}
    <p class="sm muted">Loading.</p>
  {:else}
    <Switches
      settings={snapshot.settings}
      site={tabInfo ? { id: tabInfo.provider, name: tabInfo.providerName } : null}
      {task}
      onswitch={setSwitch}
      oncollapse={setCollapse}
    />

    <LinkStatusLine status={snapshot.link} onPair={openPairing} onRetry={() => bg?.post({ k: 'reconnect' })} />

    <hr class="hair" />

    {#if notice}
      <Alert kind={notice.note ? 'note' : 'not_done'} text={notice.text} testid="notice" />
    {/if}
    {#if snapshot.lastError}
      <Alert kind="app_error" text={snapshot.lastError} testid="last-error" />
    {/if}
    {#if snapshot.dropped > 0}
      <p class="sm muted" data-testid="dropped">Ignored {snapshot.dropped} invalid {snapshot.dropped === 1 ? 'message' : 'messages'} from the app.</p>
    {/if}
    {#if !connected && snapshot.waiting > 0}
      <p class="sm muted" data-testid="waiting">
        {plural(snapshot.waiting, 'message waits', 'messages wait')} for the app and {snapshot.waiting === 1 ? 'goes' : 'go'} out once it is connected.
      </p>
    {/if}
    {#each notices as n (n.id)}
      <div class="tab-notice" data-testid="tab-notice" data-kind={n.kind}>
        <Alert kind={noticeAlertKind(n.kind)} text={n.text} />
        <button type="button" class="text-btn sm" data-testid="dismiss-notice" onclick={() => bg?.post({ k: 'dismiss', id: n.id })}>Dismiss</button>
      </div>
    {/each}

    {#if snapshot.providers.length === 0}
      <div class="note" data-testid="no-providers">
        <p>This build of Galamay supports no chat site.</p>
        <p class="sm muted">It does nothing on any page. Chat sites are added only once their pages have been recorded and tested.</p>
      </div>
    {:else if !tabInfo}
      <div class="note" data-testid="not-a-chat">
        <p>Open a supported chat page to use Galamay here.</p>
        <p class="sm muted">Supported: {snapshot.providers.map((p) => p.name).join(', ')}.</p>
      </div>
    {:else}
      <p class="chat sm" data-testid="chat-state" data-state={tabInfo.state}>
        <span class="strong">{tabInfo.providerName}</span>
        <span class="muted">{tabInfo.live ? adapterStateText(tabInfo.state) : 'Page closed or reloading'}</span>
      </p>
      {#if tabInfo.live && pageProblemText(tabInfo.problems) !== null}
        <p class="sm" data-testid="page-problem">{pageProblemText(tabInfo.problems)}</p>
      {/if}
      {#if task}
        {#key withPathStyle(snapshot.pathStyle)}
          <TaskPanel {task} {connected} session={snapshot.session} {decide} {stop} {undo} />
        {/key}
      {:else}
        <p class="sm muted" data-testid="no-task">No task in this tab yet. Ask the AI for something that needs your files.</p>
      {/if}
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
    align-items: center;
    gap: var(--gm-space-3);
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

<script lang="ts">
  import { onMount } from 'svelte';
  import type { Remember } from '../../shared/protocol.ts';
  import type { BgToPanel, Snapshot } from '../../shared/internal.ts';
  import { connectBackground, type BackgroundLink } from '../lib/background.ts';
  import { adapterStateText } from '../lib/text.ts';
  import LinkStatusLine from '../components/LinkStatusLine.svelte';
  import TaskPanel from '../components/TaskPanel.svelte';

  /** A panel opened for one tab carries `?tab=<id>`; the global panel follows the active tab. */
  const fixedTab = ((): number | null => {
    const raw = new URLSearchParams(location.search).get('tab');
    return raw !== null && /^\d{1,10}$/.test(raw) ? Number(raw) : null;
  })();

  let snapshot = $state<Snapshot | null>(null);
  let activeTab = $state<number | null>(fixedTab);
  let notice = $state<string | null>(null);
  let bg: BackgroundLink | null = null;

  const tabInfo = $derived(snapshot?.tabs.find((t) => t.tab === activeTab) ?? null);
  const task = $derived(
    snapshot?.tasks.filter((t) => t.tab === activeTab).sort((a, b) => b.updatedAt - a.updatedAt)[0] ?? null,
  );
  const connected = $derived(snapshot?.link.kind === 'connected');

  function onMessage(m: BgToPanel): void {
    if (m.k === 'snapshot') snapshot = m.snapshot;
    else if (m.k === 'refused') notice = m.why;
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

  function decide(callIds: string[], allow: boolean, remember: Remember): void {
    if (!task) return;
    notice = null;
    bg?.post({ k: 'decision', task: task.task, call_ids: callIds, allow, remember });
  }

  function stop(): void {
    if (task) bg?.post({ k: 'stop', task: task.task });
  }

  function undo(): void {
    if (task) bg?.post({ k: 'undo', task: task.task });
  }

  function openPairing(): void {
    void chrome.runtime.openOptionsPage();
  }
</script>

<main data-testid="sidepanel" data-tab={activeTab ?? ''}>
  <h1>Galamay</h1>
  {#if snapshot === null}
    <p class="muted">Loading…</p>
  {:else}
    <LinkStatusLine status={snapshot.link} onPair={openPairing} onRetry={() => bg?.post({ k: 'reconnect' })} />

    {#if notice}
      <p class="warn" role="alert" data-testid="notice">{notice}</p>
    {/if}
    {#if snapshot.lastError}
      <p class="muted" data-testid="last-error">The app reported: {snapshot.lastError}</p>
    {/if}
    {#if snapshot.dropped > 0}
      <p class="muted" data-testid="dropped">Ignored {snapshot.dropped} invalid {snapshot.dropped === 1 ? 'message' : 'messages'} from the app.</p>
    {/if}

    {#if snapshot.providers.length === 0}
      <div class="box" data-testid="no-providers">
        <p>This version of Galamay does not support any chat site yet.</p>
        <p class="muted">Support for a chat site is added only after it has been tested on that site. Until then Galamay does nothing on any page.</p>
      </div>
    {:else if !tabInfo}
      <div class="box" data-testid="not-a-chat">
        <p>Open a supported chat page to use Galamay here.</p>
        <p class="muted">Supported: {snapshot.providers.map((p) => p.name).join(', ')}.</p>
      </div>
    {:else}
      <p class="row" data-testid="chat-state" data-state={tabInfo.state}>
        <span>{tabInfo.providerName}:</span>
        <span>{tabInfo.live ? adapterStateText(tabInfo.state) : 'Page closed or reloading'}</span>
      </p>
      {#if task}
        <TaskPanel {task} {connected} {decide} {stop} {undo} />
      {:else}
        <p class="muted" data-testid="no-task">No task in this tab yet. Ask the AI for something that needs your files.</p>
      {/if}
    {/if}
  {/if}
</main>

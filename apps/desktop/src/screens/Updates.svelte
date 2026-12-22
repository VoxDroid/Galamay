<script lang="ts">
  // A newer version of Galamay: whether there is one, what it brings, and
  // installing it. Galamay can look by itself; it never installs by itself,
  // because that closes it and stops what runs.
  import type { AppState } from '../lib/state.svelte.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Tr from '../generated/i18n/Tr.svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const u = $derived(app.update);
  const busy = $derived(app.busy.has('update'));
  const running = $derived(app.processes.filter((p) => p.state === 'running').length);
  const tasks = $derived(app.history.filter((h) => h.live).length);
  // The version the question is about; another one on offer asks again.
  let asking = $state<string | null>(null);
  let error = $state<string | null>(null);

  const line = $derived.by(() => {
    switch (u.state) {
      case 'not_set_up':
        return tr('This copy was not made by a release, so it cannot look for updates. New versions are on the project page.');
      case 'not_looked':
        return tr('Galamay has not looked for a newer version yet.');
      case 'looking':
        return tr('Asking GitHub for the newest version.');
      case 'newest':
        return tr('You have the newest version.');
      case 'downloading':
        return u.percent === null ? tr('Downloading the update.') : tr('Downloading the update: {percent} percent.', { percent: u.percent });
      case 'installing':
        return tr('Galamay closes now and opens again when the update is in.');
      case 'available':
      case 'failed':
        return null;
    }
  });

  /** What closing would stop, as a whole sentence; empty when nothing runs. */
  const stops = $derived.by(() => {
    if (tasks > 0 && running > 0) {
      return tr('{tasks} and {programs} still running. Closing Galamay does what quitting does: the settings under Commands say what happens to programs.', {
        tasks: trn(tasks, '{n} task', '{n} tasks'),
        programs: trn(running, '{n} program', '{n} programs'),
      });
    }
    if (tasks > 0) {
      return trn(
        tasks,
        '{n} task still running. Closing Galamay does what quitting does: the settings under Commands say what happens to programs.',
        '{n} tasks still running. Closing Galamay does what quitting does: the settings under Commands say what happens to programs.',
      );
    }
    if (running > 0) {
      return trn(
        running,
        '{n} program still running. Closing Galamay does what quitting does: the settings under Commands say what happens to programs.',
        '{n} programs still running. Closing Galamay does what quitting does: the settings under Commands say what happens to programs.',
      );
    }
    return '';
  });

  async function look(): Promise<void> {
    error = null;
    const r = await app.lookForUpdate();
    // A failed look says so through the update's own state.
    if (!r.ok && app.update.state !== 'failed') error = r.error.message;
  }

  async function install(version: string): Promise<void> {
    asking = null;
    error = null;
    const r = await app.installUpdate(version);
    if (!r.ok && app.update.state !== 'failed') error = r.error.message;
  }

  async function openRelease(): Promise<void> {
    error = null;
    try {
      await app.backend.openNewestRelease();
    } catch {
      error = tr('The page could not be opened.');
    }
  }

  async function setAuto(e: Event & { currentTarget: HTMLInputElement }): Promise<void> {
    const box = e.currentTarget;
    const r = await app.setLookForUpdates(box.checked);
    error = r.ok ? null : r.error.message;
    box.checked = app.lookForUpdates;
  }
</script>

<section class="updates" aria-labelledby="updates-title" data-testid="updates" data-state={u.state}>
  <h2 id="updates-title" class="display d1">{tr('Updates')}</h2>
  {#if line}<p role="status" data-testid="update-line">{line}</p>{/if}

  {#if u.state === 'available'}
    {@const version = u.version}
    <p class="lg strong" data-testid="update-line"><Tr text={'Galamay {release} is out.'}>{#snippet release()}<SafeText value={version} max={40} oneLine />{/snippet}</Tr></p>
    {#if u.notes}<div class="notes" data-testid="update-notes"><SafeText value={u.notes} max={1200} /></div>{/if}
    {#if u.by_hand}
      <p data-testid="update-by-hand">{tr("This copy is portable, so you replace it yourself: download the portable zip, quit Galamay from its tray icon, and unpack the zip over this copy's folder. Your folders, history and pairing stay.")}</p>
      <div><button type="button" class="btn btn-ink" data-testid="update-page" onclick={() => void openRelease()}>{tr('Open the download page')}</button></div>
    {:else if asking === u.version}
      <Confirm
        question={tr('Update Galamay now?')}
        confirmLabel={tr('Update and reopen')}
        {busy}
        onconfirm={() => void install(u.version)}
        oncancel={() => (asking = null)}
        testid="update-confirm"
      >
        {tr('Galamay downloads the update, checks its signature, closes, and opens again in a moment.')}
        {#if stops}<span class="strong" data-testid="update-stops">{stops}</span>{/if}
      </Confirm>
    {:else}
      <div><button type="button" class="btn btn-ink" disabled={busy} data-testid="update-install" onclick={() => (asking = u.version)}>{tr('Update to {version}', { version: u.version })}</button></div>
    {/if}
  {:else if u.state === 'failed'}
    <Alert kind="failed" text={say(u.message)} testid="update-failed" />
  {/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="update-error" />{/if}

  {#if u.state === 'not_looked' || u.state === 'newest' || u.state === 'failed'}
    <div><button type="button" class="btn btn-outline" disabled={busy} data-testid="update-look" onclick={() => void look()}>{tr('Look for updates')}</button></div>
  {/if}
  {#if u.state !== 'not_set_up'}
    <label class="auto">
      <input type="checkbox" checked={app.lookForUpdates} disabled={app.busy.has('look-for-updates')} data-testid="look-for-updates" onchange={(e) => void setAuto(e)} />
      <span>
        {tr('Look for updates by itself')}
        <span class="muted sm">{tr('Twice a day Galamay asks GitHub whether a newer version exists. GitHub sees your internet address, as with any page you open there, and nothing about your files or chats. You always decide when to install.')}</span>
      </span>
    </label>
  {/if}
</section>

<style>
  .updates {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
  }

  .notes {
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
  }

  .auto {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--gm-space-3);
    align-items: start;
    cursor: pointer;
  }

  .auto > span {
    display: grid;
    gap: var(--gm-space-1);
  }
</style>

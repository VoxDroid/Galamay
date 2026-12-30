<script lang="ts">
  // Every call waiting for approval, grouped by task, newest request last.
  // Each group names the chat it came from: the site and the chat's title.
  // Each card is keyed by its preview token, which changes with anything it
  // shows, so a call that is withdrawn and replaced, even under the same id,
  // gets a new card that starts locked. After an answer the focus goes to the
  // next card, or to the heading.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { PendingApproval } from '../lib/types.ts';
  import ApprovalCall from './ApprovalCall.svelte';
  import HoldButton from '../lib/components/HoldButton.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import PlanApprovals from './PlanApprovals.svelte';
  import { accessLabel } from '../lib/access.ts';
  import { SvelteSet } from 'svelte/reactivity';
  import { tick, untrack } from 'svelte';
  import { ARM_DELAY_MS, BRIEF_FROM, REMEMBER_TEXT, canRememberForTask, commonReason, fingerprint, isBrief, needsHold } from '../lib/approval.ts';
  import { FROM_PROGRAM, allowAllLabel, nativePathsIn } from '../lib/text.ts';
  import Tr from '../generated/i18n/Tr.svelte';
  import { Stillness } from '../lib/still.svelte.ts';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  /** Cards whose "what will change" list has been on screen. */
  const seenKeys = new SvelteSet<string>();
  /** Tasks whose batch buttons are unlocked (all seen, then the delay). */
  const armedBatches = new SvelteSet<string>();
  const batchErrors = $state<Record<string, string | undefined>>({});
  /** By task: the calls that were listed when "Don't ask again" was ticked. */
  const ticked = $state<Record<string, string[] | undefined>>({});

  /** The calls of a request the engine can remember an answer for. */
  function forTask(p: PendingApproval): PendingApproval['calls'] {
    return p.calls.filter((c, i) => p.every_time?.[i] !== true && canRememberForTask([c]));
  }

  function keysOf(p: PendingApproval): string[] {
    return p.calls.map((c) => fingerprint(p.task, c));
  }

  /** The tick holds while calls only leave the list: a call that is new or changed was never agreed to. */
  function isTicked(p: PendingApproval): boolean {
    const then = ticked[p.task];
    return then !== undefined && keysOf(p).every((k) => then.includes(k));
  }

  function setTick(p: PendingApproval, on: boolean): void {
    ticked[p.task] = on ? keysOf(p) : undefined;
  }

  let section = $state<HTMLElement | null>(null);
  let heading = $state<HTMLHeadingElement | null>(null);

  /**
   * Called while the answered cards, or the answered plan, are still there.
   * What it returns puts the focus on the first plan or card after them that
   * is left, else on the heading. The page is not scrolled: a button must not
   * slide under the pointer.
   */
  function answering(answered: readonly HTMLElement[]): () => void {
    const cards = [...(section as HTMLElement).querySelectorAll<HTMLElement>('[data-testid="plan"], [data-testid="approval-call"]')];
    const from = Math.max(...answered.map((a) => cards.indexOf(a)));
    return () => {
      void tick().then(() => {
        const left = (c: HTMLElement): boolean => c.isConnected && !answered.includes(c);
        const to = cards.slice(from + 1).find(left) ?? cards.find(left) ?? heading;
        to?.focus({ preventScroll: true });
      });
    };
  }

  // Always there, so that a screen reader hears what is put into it.
  let news = $state('');
  let count = untrack(() => app.waitingCount + app.pendingPlans.length);
  $effect(() => {
    const now = app.waitingCount + app.pendingPlans.length;
    news = now > count ? trn(now, '{n} request is waiting.', '{n} requests are waiting.') : '';
    count = now;
  });

  /** Everything on this screen that takes room, from the top: when one of them goes, the ones below it move up. */
  const still = new Stillness(() => [String(app.withdrawn !== null), ...app.pendingPlans.map((p) => `${p.chat.chat}:${String(p.seq)}`), ...app.approvals.flatMap((p) => [String(rowsOf(p).length > 0), ...keysOf(p)])]);

  /** The batch key changes whenever the set of calls changes. */
  function batchKey(p: PendingApproval): string {
    return JSON.stringify(keysOf(p));
  }

  /** Batches whose unlock is already scheduled. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const scheduled = new Set<string>();

  // A batch unlocks a moment after every one of its cards has been seen. The
  // batch key changes when a call is answered on its own or replaced, so the
  // smaller batch is checked again.
  $effect(() => {
    for (const p of app.approvals) {
      const bk = batchKey(p);
      if (!scheduled.has(bk) && keysOf(p).every((k) => seenKeys.has(k))) {
        scheduled.add(bk);
        setTimeout(() => armedBatches.add(bk), ARM_DELAY_MS);
      }
    }
  });

  async function answerAll(p: PendingApproval, allow: boolean): Promise<void> {
    if (!still.holds() || !armedBatches.has(batchKey(p))) return;
    const more = allow && isTicked(p) ? forTask(p) : [];
    const once = p.calls.filter((c) => !more.includes(c));
    const group = `[data-task="${CSS.escape(p.task)}"]`;
    const cardsOf = (calls: PendingApproval['calls']): HTMLElement[] =>
      calls.map((c) => (section as HTMLElement).querySelector(`${group} [data-call="${CSS.escape(c.call_id)}"]`) as HTMLElement);
    const answeredAll = answering(cardsOf(p.calls));
    const answeredMore = more.length > 0 ? answering(cardsOf(more)) : null;
    // Two answers, since the engine remembers only what creates something.
    // That one goes first: where it is refused, nothing is decided, so a
    // delete is never left allowed behind an answer that failed.
    let r = more.length > 0 ? await app.decide(p.task, more, allow, 'task') : null;
    const half = r?.ok === true && once.length > 0;
    if ((r === null || r.ok) && once.length > 0) r = await app.decide(p.task, once, allow, 'once');
    const result = r as NonNullable<typeof r>;
    if (result.ok) {
      batchErrors[p.task] = undefined;
      answeredAll();
    } else if (half) {
      batchErrors[p.task] = tr('Only part of it was answered. What is listed still waits for you.');
      (answeredMore as () => void)();
    } else {
      // A changed request is reported by the app with the new request.
      batchErrors[p.task] = result.error.code === 'busy' || result.error.code === 'changed' ? undefined : result.error.message;
    }
  }

  /** Tasks whose simple changes are shown as rows; they stay so while the list gets shorter, so nothing grows under the pointer. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const inRows = new Set<string>();

  /** The simple changes of a request that are shown as rows. */
  function rowsOf(p: PendingApproval): PendingApproval['calls'] {
    const simple = p.calls.filter(isBrief);
    if (simple.length >= BRIEF_FROM) inRows.add(p.task);
    return inRows.has(p.task) ? simple : [];
  }

  function goalOf(task: string): string | null {
    return app.task(task)?.goal ?? null;
  }
</script>

<section use:still.watch bind:this={section} aria-labelledby="approvals-title" class="screen">
  <h1 id="approvals-title" class="display d2" tabindex="-1" bind:this={heading}>{tr('Approvals')}</h1>
  <p class="visually-hidden" aria-live="polite" data-testid="approval-news">{news}</p>

  {#if app.withdrawn}
    <Alert text={app.withdrawn} kind="note" ondismiss={() => (app.withdrawn = null)} testid="withdrawn" />
  {/if}

  <PlanApprovals {app} list={still} answering={(plan: HTMLElement) => answering([plan])} />

  {#if app.approvals.length === 0 && app.pendingPlans.length === 0}
    <div class="empty" data-testid="no-approvals">
      <p class="display d3">{tr('Nothing is waiting for you.')}</p>
      <p class="lg muted">{tr("Requests from a chat show here and in the browser's side panel.")}</p>
    </div>
  {:else}
    {#each app.approvals as p (p.task)}
      {@const goal = p.asked ?? goalOf(p.task)}
      {@const rows = rowsOf(p)}
      {@const reason = commonReason(rows)}
      {@const bk = batchKey(p)}
      {@const from = p.chat?.chat ? p.chat : (app.task(p.task)?.chat ?? p.chat)}
      {@const program = from?.site === 'program'}
      {@const single = p.calls.length === 1}
      <section class="group" data-testid="approval-group" data-task={p.task} aria-label={tr('Requests for one task')}>
        <header class="group-head">
          <p class="sm from" data-testid="approval-chat">
            {#if !program}<span class="muted">{tr('From the chat')}</span>{/if}
            <ChatName chat={from} tab={p.tab} />
          </p>
          {#if program}<p class="sm" data-testid="approval-from-program">{FROM_PROGRAM}</p>{/if}
          {#if p.asked_by}
            {@const asker = p.asked_by}
            <p class="sm strong" data-testid="approval-asked-by"><Tr text={'Asked by {who}'}>{#snippet who()}<SafeText value={asker} max={200} />{/snippet}</Tr></p>
          {/if}
          {#if p.access && (p.access !== 'full' || p.plan)}
            <p class="sm" data-testid="approval-access">
              <span class="muted">{program ? tr('Access of this program') : tr('Access in this chat')}</span>
              {p.plan ? tr('{access}, plan mode on', { access: accessLabel(p.access) }) : accessLabel(p.access)}
            </p>
          {/if}
          <p class="goal">
            <span class="sm muted">{tr('For the request')}</span>
            {#if goal}<SafeText value={goal} max={300} />{:else}<span class="muted">{tr('No request text was recorded for this task.')}</span>{/if}
          </p>
        </header>

        {#if rows.length > 0}
          <div class="shared sm" data-testid="rows-note">
            <p>
              {rows.length === p.calls.length
                ? tr('Each makes a folder, or copies or moves one file without replacing anything. Undo is in History.')
                : tr('The changes shown in one row make a folder, or copy or move one file without replacing anything. Undo is in History.')}
            </p>
            {#if reason}<p class="muted"><SafeText value={nativePathsIn(say(reason), [])} max={400} /></p>{/if}
          </div>
        {/if}

        <div class="calls" class:rows={rows.length > 0}>
          {#each p.calls as c, i (fingerprint(p.task, c))}
            {@const key = fingerprint(p.task, c)}
            <ApprovalCall
              {app}
              task={p.task}
              call={c}
              offer={p.offers?.[i]}
              row={rows.includes(c) ? { reason } : null}
              {still}
              onseen={() => seenKeys.add(key)}
              after={p.later?.[i] ?? 0}
              everyTime={p.every_time?.[i] === true}
              remember={single && isTicked(p)}
              onremember={single ? (on: boolean) => setTick(p, on) : undefined}
              answering={(card: HTMLElement) => answering([card])}
            />
          {/each}
        </div>

        <!-- Outside the batch: after half an answer there may be one card left. -->
        {#if batchErrors[p.task]}
          {@const failed = batchErrors[p.task] as string}
          <Alert kind="failed" text={say(failed)} ondismiss={() => (batchErrors[p.task] = undefined)} testid="batch-error" />
        {/if}

        {#if !single}
          {@const armed = armedBatches.has(bk) && !still.moved && !app.busy.has(`decide:${p.task}`)}
          <div class="batch" data-testid="batch">
            <p class="strong">{trn(p.calls.length, 'All {n} change for this request at once', 'All {n} changes for this request at once')}</p>
            {#if forTask(p).length > 0}
              <label class="remember sm">
                <input type="checkbox" data-testid="remember-all" disabled={!armed} checked={isTicked(p)} onchange={(e) => setTick(p, e.currentTarget.checked)} />
                <span>{REMEMBER_TEXT}</span>
              </label>
            {/if}
            <div class="buttons">
              {#if needsHold(p.calls)}
                <HoldButton label={allowAllLabel(p.calls)} glyph="approve" disabled={!armed} testid="allow-all" onconfirm={() => void answerAll(p, true)} />
              {:else}
                <button type="button" class="btn btn-accent" data-testid="allow-all" disabled={!armed} onclick={() => void answerAll(p, true)}
                  ><Glyph name="approve" size={16} /> {allowAllLabel(p.calls)}</button
                >
              {/if}
              <button type="button" class="btn btn-outline" data-testid="deny-all" disabled={!armed} onclick={() => void answerAll(p, false)}
                ><Glyph name="deny" size={16} /> {tr('Deny all')}</button
              >
              {#if !armedBatches.has(bk)}
                <span class="muted sm">{tr('Unlocks once every change above has been on screen.')}</span>
              {/if}
            </div>
          </div>
        {/if}
      </section>
    {/each}
  {/if}
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-4);
  }

  .empty {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
    padding-top: var(--gm-space-5);
  }

  .group {
    display: grid;
    gap: var(--gm-space-3);
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .group-head {
    display: grid;
    gap: var(--gm-space-1);
  }

  .from {
    min-width: 0;
  }

  .goal {
    min-width: 0;
  }

  /* The heading takes the focus after the last answer; it is no control. */
  h1:focus {
    outline: none;
  }

  .calls {
    display: grid;
    gap: var(--gm-space-3);
  }

  .calls.rows {
    gap: var(--gm-space-2);
  }

  .shared {
    display: grid;
    gap: var(--gm-space-1);
    max-width: 76ch;
  }

  .batch {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-md);
  }

  .remember {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }
</style>

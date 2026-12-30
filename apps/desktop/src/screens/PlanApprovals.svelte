<script lang="ts">
  // Plans the AI sent with plan.submit while a chat is in plan mode. The
  // plan is the AI's text, shown as plain text. Approve ends plan mode and
  // the chat goes back to the level it had; Reject keeps plan mode on and
  // can send a note back. Only the user answers here, and the page moves the
  // focus on afterwards.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { PendingPlan } from '../lib/types.ts';
  import { ACCESS_WORDS, PLAN_NOTE_MAX, accessLabel } from '../lib/access.ts';
  import ChatName from '../lib/components/ChatName.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { Stillness } from '../lib/still.svelte.ts';
  import { say, tr } from '../generated/i18n/tr.ts';

  let {
    app,
    list,
    answering,
  }: {
    app: AppState;
    /** Whether something on the screen has just moved. */
    list: Stillness;
    /** Called as an answer is sent; what it returns, once the answer was taken. */
    answering: (plan: HTMLElement) => () => void;
  } = $props();

  /** What was typed, by plan: a note for one plan says nothing about the next. */
  const notes = $state<Record<string, string | undefined>>({});
  /** By chat: when a newer plan took the place of the one answered, it is told there. */
  const errors = $state<Record<string, string | undefined>>({});

  // A plan that has just appeared cannot be answered by a press meant for what was there before.
  const keyOf = (p: PendingPlan): string => `${p.chat.chat}:${String(p.seq)}`;
  const still = new Stillness(() => app.pendingPlans.map(keyOf), true);

  function backTo(p: PendingPlan): string {
    const row = app.chatAccess.find((c) => c.chat.chat === p.chat.chat);
    return accessLabel(row?.access ?? app.defaultAccess);
  }

  async function answer(e: Event, p: PendingPlan, approve: boolean): Promise<void> {
    if (still.moved || !list.holds()) return;
    const id = p.chat.chat;
    const note = approve ? null : (notes[keyOf(p)]?.trim() ?? '') || null;
    const answered = answering((e.currentTarget as HTMLElement).closest('[data-testid="plan"]') as HTMLElement);
    const r = await app.answerPlan(id, p.seq, approve, note);
    errors[id] = r.ok ? undefined : r.error.message;
    if (!r.ok) return;
    notes[keyOf(p)] = undefined;
    answered();
  }
</script>

{#if app.pendingPlans.length > 0}
  <h2 class="display d1">{ACCESS_WORDS.plansHeading}</h2>
  {#each app.pendingPlans as p (keyOf(p))}
    {@const id = p.chat.chat}
    {@const busy = still.moved || list.moved || app.busy.has(`plan:${id}`)}
    <section class="plan" tabindex="-1" data-testid="plan" aria-label={tr('A plan waiting for your answer')}>
      <p class="sm from">
        <span class="muted">{tr('From the chat')}</span>
        <ChatName chat={p.chat} />
      </p>
      <div class="text" data-testid="plan-text"><SafeText value={p.text} max={4000} /></div>
      <label class="note sm">
        <span class="muted">{tr('Note for the AI if you reject (optional)')}</span>
        <textarea
          rows="2"
          maxlength={PLAN_NOTE_MAX}
          data-testid="plan-note"
          value={notes[keyOf(p)] ?? ''}
          oninput={(e) => (notes[keyOf(p)] = e.currentTarget.value)}
        ></textarea>
      </label>
      {#if errors[id]}
        {@const failed = errors[id]}
        <Alert kind="failed" text={say(failed)} ondismiss={() => (errors[id] = undefined)} testid="plan-error" />
      {/if}
      <div class="buttons">
        <button type="button" class="btn btn-accent" data-testid="plan-approve" disabled={busy} onclick={(e) => void answer(e, p, true)}
          ><Glyph name="approve" size={16} /> {tr('Approve the plan')}</button
        >
        <button type="button" class="btn btn-outline" data-testid="plan-reject" disabled={busy} onclick={(e) => void answer(e, p, false)}
          ><Glyph name="deny" size={16} /> {tr('Reject')}</button
        >
      </div>
      <p class="muted sm" data-testid="plan-effect">{tr('Approving ends plan mode: the chat goes back to {level}. Rejecting keeps plan mode on.', { level: backTo(p) })}</p>
    </section>
  {/each}
{/if}

<style>
  .plan {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-sm);
    min-width: 0;
  }

  .from {
    min-width: 0;
  }

  /* An answered plan hands the focus to the next one. */
  .plan:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .text {
    min-width: 0;
    max-height: 360px;
    overflow: auto;
    padding: var(--gm-space-3);
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
  }

  .note {
    display: grid;
    gap: var(--gm-space-1);
  }

  textarea {
    font: inherit;
    font-size: var(--gm-size-md);
    color: var(--gm-text);
    background: var(--gm-sunk);
    border: var(--gm-border-hair) solid var(--gm-line-strong);
    border-radius: var(--gm-radius-sm);
    padding: var(--gm-space-2) var(--gm-space-3);
    width: 100%;
    resize: vertical;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-3);
  }
</style>

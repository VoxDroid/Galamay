<script lang="ts">
  import { activityText, STILL_WORKING, ticks, type Activity } from '../../shared/activity.ts';
  import { tr, trKey } from '../../generated/i18n/tr.ts';

  let {
    activity,
    sendNow,
    resume,
  }: {
    activity: Activity;
    /** Sends the results Galamay typed but could not send (a paused task that says so). */
    sendNow: () => void;
    /** Lets a paused task go on, where the app allows it. */
    resume: () => void;
  } = $props();

  let now = $state(Date.now());
  // A running call's seconds tick here; nothing else needs a timer.
  $effect(() => {
    if (!ticks(activity)) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
  const paused = $derived(activity.kind === 'paused');
</script>

<div class="activity" data-testid="activity" data-kind={activity.kind}>
  <p class="sm line">
    {#if !paused}<span class="spinner" aria-hidden="true"></span>{/if}
    <span data-testid="activity-text">{activityText(activity, now)}</span>
  </p>
  {#if activity.kind === 'running'}
    <p class="sm muted" data-testid="activity-note">{trKey(STILL_WORKING)}</p>
  {/if}
  {#if paused && (activity.sendNow === true || activity.canContinue === true)}
    <div class="actions">
      {#if activity.sendNow === true}
        <button type="button" class="btn btn-outline" data-testid="send-now" onclick={sendNow}>{tr('Send now')}</button>
      {/if}
      {#if activity.canContinue === true}
        <button type="button" class="btn btn-outline" data-testid="continue" onclick={resume}>{tr('Continue')}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .activity {
    display: grid;
    gap: var(--gm-space-2);
    margin-bottom: var(--gm-space-3);
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--gm-space-2);
    margin: 0;
  }
  .actions {
    display: flex;
    gap: var(--gm-space-2);
  }
  .spinner {
    flex: none;
    width: 12px;
    height: 12px;
    border: 2px solid var(--gm-line-strong);
    border-top-color: var(--gm-text);
    border-radius: 50%;
    animation: gm-spin 0.9s linear infinite;
  }
  @keyframes gm-spin {
    to {
      transform: rotate(360deg);
    }
  }
  /* Reduced motion: a still ring, the words say the rest. */
  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
      border-top-color: var(--gm-line-strong);
    }
  }
</style>

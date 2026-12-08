<script lang="ts">
  import type { Remember } from '../../shared/protocol.ts';
  import type { ApprovalView } from '../../shared/internal.ts';

  let {
    approval,
    connected,
    decide,
  }: {
    approval: ApprovalView;
    connected: boolean;
    decide: (callIds: string[], allow: boolean, remember: Remember) => void;
  } = $props();

  let remember = $state<Remember>('once');

  const open = $derived(approval.calls.filter((c) => approval.decided[c.call_id] === undefined).map((c) => c.call_id));
</script>

<section class="box approval" data-testid="approval" aria-label="Approval needed">
  <h2>Approval needed</h2>
  {#if !connected}
    <p class="warn" data-testid="approval-offline">The Galamay app is not connected. You can decide once it is back.</p>
  {/if}
  <fieldset class="remember">
    <legend>Remember my choice</legend>
    <label><input type="radio" name="remember" value="once" bind:group={remember} data-testid="remember-once" /> Only this time</label>
    <label><input type="radio" name="remember" value="task" bind:group={remember} data-testid="remember-task" /> For this task</label>
  </fieldset>

  <ol class="plain calls">
    {#each approval.calls as call (call.call_id)}
      {@const decided = approval.decided[call.call_id]}
      <li class="call" data-testid="approval-call" data-call-id={call.call_id}>
        <div class="row head">
          <span class="tool">{call.tool}</span>
          <span class="risk risk-{call.risk}">{call.risk}</span>
          <span class="muted">{call.reversible ? 'can be undone' : 'cannot be undone'}</span>
        </div>
        <p class="summary">{call.summary}</p>
        {#if call.reason}<p class="muted">{call.reason}</p>{/if}
        <ul class="effects" data-testid="approval-effects">
          {#each call.effects as effect, i (i)}
            <li data-testid="approval-effect" data-op={effect.op}>
              <span class="op">{effect.op}</span>
              {#if 'from' in effect}
                <span class="field" data-testid="effect-from"><span class="muted">from</span> {effect.from}</span>
                <span class="field" data-testid="effect-to"><span class="muted">to</span> {effect.to}</span>
              {:else}
                <span class="field" data-testid="effect-path">{effect.path}</span>
              {/if}
            </li>
          {/each}
        </ul>
        {#if decided}
          <p class={decided === 'allowed' ? 'ok' : 'danger-text'} data-testid="call-decided">{decided === 'allowed' ? 'Allowed' : 'Denied'}</p>
        {:else}
          <div class="row">
            <button class="primary" disabled={!connected} data-testid="allow-call" onclick={() => decide([call.call_id], true, remember)}>Allow</button>
            <button disabled={!connected} data-testid="deny-call" onclick={() => decide([call.call_id], false, remember)}>Deny</button>
          </div>
        {/if}
      </li>
    {/each}
  </ol>

  {#if open.length > 1}
    <div class="row batch">
      <button class="primary" disabled={!connected} data-testid="allow-all" onclick={() => decide(open, true, remember)}>Allow all {open.length}</button>
      <button disabled={!connected} data-testid="deny-all" onclick={() => decide(open, false, remember)}>Deny all {open.length}</button>
    </div>
  {/if}
</section>

<style>
  .approval {
    border-color: var(--color-warn);
  }
  .remember {
    border: none;
    padding: 0;
    margin: 0 0 var(--space-3);
    display: flex;
    gap: var(--space-4);
    flex-wrap: wrap;
  }
  .remember legend {
    padding: 0;
    margin-bottom: var(--space-2);
    color: var(--color-muted);
  }
  .call {
    border-top: var(--border-width) solid var(--color-border);
    padding: var(--space-3) 0;
  }
  .tool,
  .op {
    font-family: var(--font-mono);
    font-size: var(--font-size-small);
  }
  .risk {
    font-size: var(--font-size-small);
    color: var(--color-warn);
  }
  .risk-delete,
  .risk-overwrite {
    color: var(--color-danger);
  }
  .summary {
    margin: var(--space-2) 0;
    overflow-wrap: anywhere;
  }
  .effects {
    margin: 0 0 var(--space-3);
    padding-left: var(--space-5);
    max-height: var(--pre-max-height);
    overflow: auto;
    font-size: var(--font-size-small);
    overflow-wrap: anywhere;
  }
  .field {
    margin-left: var(--space-3);
  }
  .batch {
    border-top: var(--border-width) solid var(--color-border);
    padding-top: var(--space-3);
  }
</style>

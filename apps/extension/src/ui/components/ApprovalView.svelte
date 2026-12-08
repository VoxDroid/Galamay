<script lang="ts">
  // The calls waiting for the user's answer. What will change comes first,
  // in the engine's own words and paths, shown as text with hidden characters
  // escaped. Deletes and replacements need a press and hold; nothing is
  // pre-selected except answering only this once.
  import type { CallPreview, Remember } from '../../shared/protocol.ts';
  import { partsMissing, type ApprovalView } from '../../shared/internal.ts';
  import { OP_WORDS, RISK_WORDS, allowAllLabel, allowLabel, needsHold, plural, toolInfo } from '../lib/text.ts';
  import { effectPaths, nativePathsIn, proseParts } from '../lib/visible.ts';
  import Chip from './Chip.svelte';
  import FolderContents from './FolderContents.svelte';
  import Glyph from './Glyph.svelte';
  import HoldButton from './HoldButton.svelte';
  import PathText from './PathText.svelte';
  import Pieces from './Pieces.svelte';
  import SafeText from './SafeText.svelte';

  let {
    approval,
    connected,
    checking = false,
    decide,
  }: {
    approval: ApprovalView;
    connected: boolean;
    /** The request is from before the app reconnected and the app has not sent it again yet. */
    checking?: boolean;
    /** Answers exactly the call previews shown: each goes back with its own preview. */
    decide: (calls: CallPreview[], allow: boolean, remember: Remember) => void;
  } = $props();

  let remember = $state<Remember>('once');

  // Only a request the app sent in this session can be answered (see TaskView.session).
  const canAnswer = $derived(connected && !checking);

  const openCalls = $derived(approval.calls.filter((c) => approval.decided[c.call_id] === undefined));
  const holdAll = $derived(needsHold(openCalls));
  const missing = $derived(partsMissing(approval));
  // While parts are missing, the batch buttons answer only what is shown, and say so.
  const allLabel = $derived(missing > 0 ? `Allow the ${plural(openCalls.length, 'change', 'changes')} shown so far` : allowAllLabel(openCalls.length));
  const denyLabel = $derived(missing > 0 ? `Deny the ${openCalls.length} shown so far` : `Deny all ${openCalls.length}`);

  /** The effect that names the folder whose contents are shown: the one deleted or moved. */
  function contentsAt(call: CallPreview): number {
    return call.effects.findIndex((e) => e.op === 'delete' || e.op === 'move');
  }
</script>

<section class="approval" class:checking data-testid="approval" data-checking={checking} aria-label="Waiting for your answer" aria-busy={checking}>
  <p class="sm muted">
    {plural(approval.calls.length, 'change asks', 'changes ask')} for your answer. Read what each one will change first.
  </p>

  {#if missing > 0 && approval.parts}
    <div class="offline sm" data-testid="approval-parts">
      <Glyph name="waiting" size={16} />
      <span
        >More changes of this step are still coming from the app: {approval.parts.got.length} of {approval.parts.of} parts have arrived. You can
        answer the ones shown; nothing runs until every change of the step is answered.</span
      >
    </div>
  {/if}

  {#if !connected}
    <div class="offline sm" data-testid="approval-offline">
      <Glyph name="disconnected" size={16} />
      <span>The Galamay app is not connected. You can answer once it is back and has confirmed that this request is still open.</span>
    </div>
  {:else if checking}
    <div class="offline sm" data-testid="approval-checking" role="status">
      <Glyph name="waiting" size={16} />
      <span>Checking with the Galamay app whether this request is still open. You can answer once the app confirms it.</span>
    </div>
  {/if}

  <fieldset class="remember">
    <legend class="sm strong">Remember my answer</legend>
    <label class="sm"
      ><input type="radio" name="remember" value="once" bind:group={remember} data-testid="remember-once" /> Only this time</label
    >
    <label class="sm"
      ><input type="radio" name="remember" value="task" bind:group={remember} data-testid="remember-task" /> For the rest of this task.
      Deleting and replacing files still ask each time.</label
    >
  </fieldset>

  <ol class="plain calls">
    {#each approval.calls as call (call.call_id)}
      {@const decided = approval.decided[call.call_id]}
      {@const tool = toolInfo(call.tool)}
      {@const hold = needsHold([call])}
      <li class="card call reach" data-palette="approval" data-testid="approval-call" data-call-id={call.call_id}>
        <header class="head">
          <span class="tool-glyph"><Glyph name={tool.glyph} size={16} /></span>
          <span class="strong sm tool untrusted"><Pieces pieces={proseParts(tool.words, true)} /></span>
          <span class="spacer"></span>
          <Chip look={{ palette: 'approval', glyph: 'needs-approval', word: 'needs approval' }} />
        </header>

        <div class="prompt raised">
          <p class="lg question"><SafeText value={nativePathsIn(call.summary, effectPaths(call.effects))} max={400} testid="approval-summary" /></p>

          <div class="change">
            <p class="strong sm">
              What will change{call.effects.length > 1 ? ` (${plural(call.effects.length, 'item', 'items')})` : ''}
            </p>
            <ul class="plain effects well" data-testid="approval-effects">
              {#each call.effects as effect, i (i)}
                {@const holds = call.contents !== undefined && i === contentsAt(call)}
                <li class="effect" data-testid="approval-effect" data-op={effect.op}>
                  <span class="op sm strong">{OP_WORDS[effect.op]}</span>
                  {#if 'from' in effect}
                    <PathText value={effect.from} testid="effect-from" />
                    <span class="muted sm">to</span>
                    <PathText value={effect.to} testid="effect-to" />
                  {:else}
                    <PathText value={effect.path} testid="effect-path" />
                  {/if}
                  {#if holds && call.contents}<FolderContents contents={call.contents} />{/if}
                </li>
              {:else}
                <li class="muted sm">The app did not list the paths for this request.</li>
              {/each}
              {#if call.contents && contentsAt(call) < 0}
                <li class="effect"><FolderContents contents={call.contents} /></li>
              {/if}
            </ul>
          </div>

          <dl class="facts sm">
            <div>
              <dt class="muted">Kind of change</dt>
              <dd class="strong">{RISK_WORDS[call.risk]}</dd>
            </div>
            <div>
              <dt class="muted">Undo</dt>
              <dd>{call.reversible ? 'Can be undone from this panel' : 'Cannot be undone'}</dd>
            </div>
            {#if call.reason}
              <div>
                <dt class="muted">Why it asks</dt>
                <dd><SafeText value={nativePathsIn(call.reason, effectPaths(call.effects))} max={400} /></dd>
              </div>
            {/if}
          </dl>

          {#if decided}
            <p class="decided sm strong" data-decided={decided} data-testid="call-decided">
              <Glyph name={decided === 'allowed' ? 'approve' : 'denied'} size={16} />{decided === 'allowed' ? 'Allowed' : 'Denied'}
            </p>
          {:else}
            <div class="buttons">
              {#if hold}
                <HoldButton
                  label={allowLabel(call)}
                  glyph={call.risk === 'delete' ? 'delete' : 'write'}
                  disabled={!canAnswer}
                  testid="allow-call"
                  onconfirm={() => decide([call], true, remember)}
                />
              {:else}
                <button
                  type="button"
                  class="btn btn-accent"
                  disabled={!canAnswer}
                  data-testid="allow-call"
                  onclick={() => decide([call], true, remember)}><Glyph name="approve" size={16} /> {allowLabel(call)}</button
                >
              {/if}
              <button
                type="button"
                class="btn btn-outline"
                disabled={!canAnswer}
                data-testid="deny-call"
                onclick={() => decide([call], false, remember)}><Glyph name="deny" size={16} /> Deny</button
              >
            </div>
          {/if}
        </div>
      </li>
    {/each}
  </ol>

  {#if openCalls.length > 1}
    <div class="batch">
      {#if holdAll}
        <HoldButton label={allLabel} glyph="approve" disabled={!canAnswer} testid="allow-all" onconfirm={() => decide(openCalls, true, remember)} />
      {:else}
        <button type="button" class="btn btn-accent" disabled={!canAnswer} data-testid="allow-all" onclick={() => decide(openCalls, true, remember)}
          ><Glyph name="approve" size={16} /> {allLabel}</button
        >
      {/if}
      <button type="button" class="btn btn-outline" disabled={!canAnswer} data-testid="deny-all" onclick={() => decide(openCalls, false, remember)}
        ><Glyph name="deny" size={16} /> {denyLabel}</button
      >
    </div>
  {/if}
</section>

<style>
  .approval {
    display: grid;
    gap: var(--gm-space-4);
    min-width: 0;
  }

  /* A request being checked is shown, greyed, and cannot be answered. */
  .checking .calls,
  .checking .remember,
  .checking .batch {
    opacity: 0.55;
  }

  .offline {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-left: 3px solid var(--gm-text);
    border-radius: 0 var(--gm-radius-sm) var(--gm-radius-sm) 0;
  }

  .remember {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  .remember legend {
    padding: 0;
    margin-bottom: var(--gm-space-2);
  }

  .remember label {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .calls {
    display: grid;
    gap: var(--gm-space-3);
  }

  .call {
    display: grid;
    gap: var(--gm-space-4);
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .tool-glyph {
    color: var(--gm-text-muted);
    display: inline-flex;
  }

  .tool {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  .prompt {
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-4);
    min-width: 0;
  }

  .question {
    min-width: 0;
  }

  .change {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  /* A plan has at most four effects; nothing here scrolls out of sight, the folder contents included. */
  .effects {
    display: grid;
    gap: var(--gm-space-3);
  }

  .effect {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .op {
    color: var(--gm-text-muted);
  }

  .facts {
    margin: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .facts > div {
    display: grid;
    grid-template-columns: 7.5em minmax(0, 1fr);
    gap: var(--gm-space-3);
  }

  dd {
    margin: 0;
    min-width: 0;
  }

  .buttons,
  .batch {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .buttons {
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .decided {
    display: flex;
    align-items: center;
    gap: var(--gm-space-2);
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .decided[data-decided='allowed'] {
    color: var(--gm-status-done-fg);
  }
</style>

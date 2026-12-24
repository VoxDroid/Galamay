<script lang="ts">
  // The calls waiting for the user's answer. What will change comes first,
  // in the engine's own words and paths, shown as text with hidden characters
  // escaped. Deletes and replacements need a press and hold; nothing is
  // pre-selected except answering only this once. The app's newest request is
  // the whole offer: a call it leaves out is gone from here, and a call
  // answered from here shows as sent until the app settles it, never as
  // allowed or denied on this panel's own word. The buttons of a call stay
  // locked until the end of what it will change has been on screen and a
  // moment has passed (src/ui/lib/seen.ts), as in the desktop app, so the
  // next request appearing under the pointer cannot be clicked through. The
  // same holds when a call leaves the list and the next one moves up
  // (src/ui/lib/still.svelte.ts).
  import type { CallPreview, Remember } from '../../shared/protocol.ts';
  import { partsMissing, type ApprovalView } from '../../shared/internal.ts';
  import {
    OP_WORDS,
    RISK_WORDS,
    APP_ONLY_WORDS,
    BRIEF_FROM,
    SENT_LOOK,
    allowAllLabel,
    allowLabel,
    holdText,
    appOnly,
    canRememberForTask,
    changesAfter,
    commonReason,
    denyCascadeText,
    isBrief,
    needsHold,
    sentText,
    toolInfo,
  } from '../lib/text.ts';
  import { TASK_REMEMBER_WORDS } from '../../shared/approval-modes.ts';
  import { effectPaths, nativePathsIn, proseParts } from '../lib/visible.ts';
  import Chip from './Chip.svelte';
  import FolderContents from './FolderContents.svelte';
  import FileContent from './FileContent.svelte';
  import CommandView from './CommandView.svelte';
  import ExternalView from './ExternalView.svelte';
  import Glyph from './Glyph.svelte';
  import HoldButton from './HoldButton.svelte';
  import PathText from './PathText.svelte';
  import Pieces from './Pieces.svelte';
  import SafeText from './SafeText.svelte';
  import { ArmedCalls, seen } from '../lib/seen.ts';
  import { Stillness } from '../lib/still.svelte.ts';
  import { say, tr, trKey, trn } from '../../generated/i18n/tr.ts';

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

  let alsoForTask = $state(false);

  /**
   * "Also allow for this task" is offered only when every call shown creates
   * something (risk `write`) and none moves a whole folder (protocol section
   * 7 items 7 and 8, "Approval modes"), as in the desktop app. Otherwise
   * every answer counts for this time only.
   */
  const rememberable = $derived(canRememberForTask(approval.calls));
  const chosen = $derived<Remember>(rememberable && alsoForTask ? 'task' : 'once');


  // Only a request the app sent in this session can be answered (see TaskView.session).
  const canAnswer = $derived(connected && !checking);

  const openCalls = $derived(approval.calls.filter((c) => approval.sent[c.call_id] === undefined));
  const holdAll = $derived(needsHold(openCalls));
  // One call that only the app can allow takes Allow all away; Deny all stays.
  const anyAppOnly = $derived(openCalls.some((c) => appOnly(c)));
  const missing = $derived(partsMissing(approval));
  // While parts are missing, the batch buttons answer only what is shown, and say so.
  const allLabel = $derived(missing > 0 ? trn(openCalls.length, 'Allow the {n} change shown so far', 'Allow the {n} changes shown so far') : allowAllLabel(openCalls.length));
  const holdAllLabel = $derived(
    missing > 0
      ? trn(openCalls.length, 'Hold to allow the {n} change shown so far', 'Hold to allow the {n} changes shown so far')
      : trn(openCalls.length, 'Hold to allow all {n} change', 'Hold to allow all {n} changes'),
  );
  const denyLabel = $derived(
    missing > 0
      ? trn(openCalls.length, 'Deny the {n} shown so far', 'Deny the {n} shown so far', { n: String(openCalls.length) })
      : trn(openCalls.length, 'Deny all {n}', 'Deny all {n}', { n: String(openCalls.length) }),
  );

  // Which calls may be answered yet; `tick` makes the buttons follow the arming.
  let tick = $state(0);
  const arm = new ArmedCalls(() => (tick += 1));
  $effect(() => () => arm.dispose());
  // A call is armed for what it shows: a request sent again with another preview for the same call is new, and is read again.
  const armKey = (c: CallPreview): string => `${c.call_id} ${c.preview}`;
  const armed = (c: CallPreview): boolean => tick >= 0 && arm.isArmed(armKey(c));
  const allArmed = $derived(openCalls.every((c) => armed(c)));
  // Simple changes are shown as rows once there are a few, and stay so while the list gets shorter: nothing grows under the pointer.
  let inRows = false;
  const rows = $derived.by(() => {
    const brief = approval.calls.filter(isBrief);
    if (brief.length >= BRIEF_FROM) inRows = true;
    return inRows ? brief : [];
  });

  // The lines above the calls count too, and how each call is drawn: one that was answered has no buttons any more, and one shown as a row is short.
  const still = new Stillness(() => [
    JSON.stringify([connected, checking, missing > 0, rememberable, rows.length > 0]),
    ...approval.calls.map((c) => `${armKey(c)} ${approval.sent[c.call_id] ?? ''} ${String(rows.includes(c))}`),
  ]);
  const locked = $derived(!canAnswer || still.moved);

  /** Every answer goes through here: a locked button answers nothing, however it was pressed. */
  function answer(calls: CallPreview[], allow: boolean): void {
    if (!still.holds() || locked || !calls.every(armed)) return;
    decide(calls, allow, allow ? chosen : 'once');
  }
  const sharedReason = $derived(commonReason(rows));

  /** The effect that names the folder whose contents are shown: the one deleted or moved. */
  function contentsAt(call: CallPreview): number {
    return call.effects.findIndex((e) => e.op === 'delete' || e.op === 'move');
  }
</script>

<section use:still.watch class="approval" class:checking data-testid="approval" data-checking={checking} aria-label={tr('Waiting for your answer')} aria-busy={checking}>
  <p class="sm muted">
    {trn(approval.calls.length, '{n} change asks for your answer. Read what each one will change first.', '{n} changes ask for your answer. Read what each one will change first.')}
  </p>

  {#if missing > 0 && approval.parts}
    <div class="offline sm" data-testid="approval-parts">
      <Glyph name="waiting" size={16} />
      <span
        >{tr('More changes of this step are still coming from the app: {length} of {of} parts have arrived. You can answer the ones shown; nothing runs until every change of the step is answered.', { length: approval.parts.got.length, of: approval.parts.of })}</span
      >
    </div>
  {/if}

  {#if !connected}
    <div class="offline sm" data-testid="approval-offline">
      <Glyph name="disconnected" size={16} />
      <span>{tr('The Galamay app is not connected. You can answer once it is back and has confirmed that this request is still open.')}</span>
    </div>
  {:else if checking}
    <div class="offline sm" data-testid="approval-checking" role="status">
      <Glyph name="waiting" size={16} />
      <span>{tr('Checking with the Galamay app whether this request is still open. You can answer once the app confirms it.')}</span>
    </div>
  {/if}

  {#if rememberable}
    <label class="remember sm"
      ><input type="checkbox" bind:checked={alsoForTask} data-testid="remember-task" />
      <span>{trKey(TASK_REMEMBER_WORDS)}</span></label
    >
  {/if}

  {#if rows.length > 0}
    <div class="shared sm" data-testid="rows-note">
      <p>
        {rows.length === approval.calls.length
          ? tr('Each of them makes a folder, or copies or moves one file without replacing anything. All of that can be undone.')
          : tr('Each change shown in one row makes a folder, or copies or moves one file without replacing anything. All of that can be undone.')}
      </p>
      {#if sharedReason}<p class="muted"><SafeText value={nativePathsIn(say(sharedReason), [])} max={400} /></p>{/if}
    </div>
  {/if}

  <ol class="plain calls">
    {#each approval.calls as call (armKey(call))}
      {@const sent = approval.sent[call.call_id]}
      {@const tool = toolInfo(call.tool)}
      {@const hold = needsHold([call])}
      {@const after = changesAfter(approval, call.call_id)}
      {@const row = rows.includes(call)}
      <li class="card call reach" class:row data-palette="approval" data-testid="approval-call" data-call-id={call.call_id}>
        {#if !row}
        <header class="head">
          <span class="tool-glyph"><Glyph name={tool.glyph} size={16} /></span>
          <span class="strong sm tool untrusted"><Pieces pieces={proseParts(tool.words, true)} /></span>
          <span class="spacer"></span>
          <Chip look={sent ? SENT_LOOK : { palette: 'approval', glyph: 'needs-approval', word: tr('needs approval') }} />
        </header>
        {/if}

        <div class="prompt" class:raised={!row}>
          {#if !row}
          <p class="lg question"><SafeText value={nativePathsIn(say(call.summary), effectPaths(call.effects))} max={400} testid="approval-summary" /></p>
          {/if}

          {#if call.command}
            {@const at = call.effects.find((e) => e.op === 'run')}
            <CommandView command={call.command} folder={at && 'path' in at ? at.path : null} />
          {:else if call.external}
            <ExternalView external={call.external} tool={call.tool} />
          {:else}
          <div class="change">
            {#if !row}
            <p class="strong sm">
              {call.effects.length > 1 ? trn(call.effects.length, 'What will change ({n} item)', 'What will change ({n} items)') : tr('What will change')}
            </p>
            {/if}
            <ul class="plain effects" class:well={!row} data-testid="approval-effects">
              {#each call.effects as effect, i (i)}
                {@const holds = call.contents !== undefined && i === contentsAt(call)}
                <li class="effect" data-testid="approval-effect" data-op={effect.op}>
                  <span class="op sm strong">{OP_WORDS[effect.op]}</span>
                  {#if 'from' in effect}
                    <PathText value={effect.from} testid="effect-from" copy={tr('Copy the path it comes from')} />
                    <span class="muted sm">{tr('to')}</span>
                    <PathText value={effect.to} testid="effect-to" copy={tr('Copy the path it goes to')} />
                  {:else}
                    <PathText value={effect.path} testid="effect-path" copy={tr('Copy the path')} />
                  {/if}
                  {#if holds && call.contents}<FolderContents contents={call.contents} />{/if}
                  {#if call.content && i === 0 && call.effects.length === 1}<FileContent content={call.content} />{/if}
                </li>
              {:else}
                <li class="muted sm">{tr('The app did not list the paths for this request.')}</li>
              {/each}
              {#if call.contents && contentsAt(call) < 0}
                <li class="effect"><FolderContents contents={call.contents} /></li>
              {/if}
              {#if call.content && call.effects.length !== 1}
                <li class="effect"><FileContent content={call.content} /></li>
              {/if}
            </ul>
          </div>
          {/if}

          {#if !row}
          <dl class="facts sm">
            <div>
              <dt class="muted">{tr('Kind of change')}</dt>
              <dd class="strong">{RISK_WORDS[call.risk]}</dd>
            </div>
            <div>
              <dt class="muted">{tr('Undo')}</dt>
              <dd>{call.reversible ? tr('Can be undone: here while this panel lists the task, and from History in the Galamay app') : tr('Cannot be undone')}</dd>
            </div>
            {#if call.reason}
              <div>
                <dt class="muted">{tr('Why it asks')}</dt>
                <dd><SafeText value={nativePathsIn(say(call.reason), effectPaths(call.effects))} max={400} /></dd>
              </div>
            {/if}
          </dl>
          {:else if call.reason && call.reason !== sharedReason}
            <p class="sm muted" data-testid="row-reason"><SafeText value={nativePathsIn(say(call.reason), effectPaths(call.effects))} max={400} /></p>
          {/if}
          <div class="end" aria-hidden="true" use:seen={() => arm.seen(armKey(call))}></div>

          {#if sent}
            <p class="sent sm" data-sent={sent} data-testid="call-sent" role="status">{sentText(sent)}</p>
          {:else}
            <div class="buttons">
              {#if appOnly(call)}
                <p class="sm strong" data-testid="app-only-note">{APP_ONLY_WORDS}</p>
              {:else if hold}
                <HoldButton
                  words={holdText(allowLabel(call))}
                  glyph={call.risk === 'delete' ? 'delete' : 'write'}
                  disabled={locked || !armed(call)}
                  testid="allow-call"
                  onconfirm={() => answer([call], true)}
                />
              {:else}
                <button
                  type="button"
                  class="btn btn-accent"
                  disabled={locked || !armed(call)}
                  data-testid="allow-call"
                  onclick={() => answer([call], true)}><Glyph name="approve" size={16} />{` ${allowLabel(call)}`}</button
                >
              {/if}
              <button
                type="button"
                class="btn btn-outline"
                disabled={locked || !armed(call)}
                data-testid="deny-call"
                onclick={() => answer([call], false)}><Glyph name="deny" size={16} />{` ${tr('Deny')}`}</button
              >
              {#if canAnswer && !armed(call)}
                <span class="muted sm" data-testid="locked-hint">{tr('Read what will change first.')}</span>
              {/if}
            </div>
            {#if after > 0}
              <p class="sm muted" data-testid="deny-cascade" data-after={after}>{denyCascadeText(after)}</p>
            {/if}

          {/if}
        </div>
      </li>
    {/each}
  </ol>

  {#if openCalls.length > 1}
    <div class="batch">
      {#if anyAppOnly}
        <p class="sm strong" data-testid="app-only-batch">{APP_ONLY_WORDS}</p>
      {:else if holdAll}
        <HoldButton words={holdAllLabel} glyph="approve" disabled={locked || !allArmed} testid="allow-all" onconfirm={() => answer(openCalls, true)} />
      {:else}
        <button type="button" class="btn btn-accent" disabled={locked || !allArmed} data-testid="allow-all" onclick={() => answer(openCalls, true)}
          ><Glyph name="approve" size={16} />{` ${allLabel}`}</button
        >
      {/if}
      <button type="button" class="btn btn-outline" disabled={locked || !allArmed} data-testid="deny-all" onclick={() => answer(openCalls, false)}
        ><Glyph name="deny" size={16} />{` ${denyLabel}`}</button
      >
      {#if canAnswer && !allArmed}
        <span class="muted sm" data-testid="locked-hint-all">{tr('Scroll through every change to unlock these buttons.')}</span>
      {/if}

    </div>
  {/if}
</section>

<style>
  .approval {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-4);
    min-width: 0;
  }

  .shared {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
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
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
    min-width: 0;
  }

  .calls {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-3);
  }

  .call {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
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
    overflow-wrap: anywhere;
  }

  .spacer {
    flex: 1;
  }

  .prompt {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-4);
    min-width: 0;
  }

  .row .prompt {
    gap: var(--gm-space-2);
    padding: 0;
  }

  .row .buttons {
    padding-top: 0;
    border-top: 0;
  }

  .question {
    min-width: 0;
  }

  .change {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }

  /* A call has at most one effect (protocol section 3); nothing here scrolls out of sight, the folder contents included. */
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

  .sent {
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }
</style>

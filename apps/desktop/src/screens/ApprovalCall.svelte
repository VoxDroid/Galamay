<script lang="ts">
  // One call waiting for approval: what happens and where, the lines that
  // change, then the buttons; why it asks is one click away. The buttons
  // stay locked until the end of that list has been on screen and a moment
  // has passed, so an approval that appears under the pointer cannot be
  // clicked through. Nothing is pre-selected. Deletes and replacements need a
  // press and hold. A folder to delete or move shows what it holds. After an
  // answer the page moves the focus on.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { CallPreview, RuleOffers } from '../lib/types.ts';
  import Glyph from '../lib/components/Glyph.svelte';
  import ExactText from '../lib/components/ExactText.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import HoldButton from '../lib/components/HoldButton.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import ContentView from '../lib/components/ContentView.svelte';
  import CommandView from '../lib/components/CommandView.svelte';
  import ExtraCallView from '../lib/components/ExtraCallView.svelte';
  import {
    ARM_DELAY_MS,
    CHAT_SENTENCE,
    COMMAND_SENTENCE,
    EXTERNAL_SENTENCE,
    REMEMBER_TEXT,
    WEB_SENTENCE,
    WEB_SERVER,
    canRememberForTask,
    effectsSayAll,
    listableHost,
    needsHold,
    webTarget,
  } from '../lib/approval.ts';
  import { OP_WORDS, RULE_WORDS, allowLabel, folderContentsLine, kindOfChange, nativePathsIn, toolInfo, visibleProse } from '../lib/text.ts';
  import { seen } from '../lib/seen.ts';
  import type { Stillness } from '../lib/still.svelte.ts';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let {
    app,
    task,
    call,
    offer,
    row = null,
    still,
    onseen,
    after = 0,
    everyTime = false,
    remember = false,
    onremember,
    answering,
  }: {
    app: AppState;
    task: string;
    call: CallPreview;
    offer?: RuleOffers | undefined;
    /** Shown as one row among simple changes; the page says what they share, this reason included. */
    row?: { reason: string } | null;
    /** Whether the list has just moved: another request may have come under the pointer. */
    still: Stillness;
    onseen: () => void;
    /** How many later changes of the reply do not run when it is denied. */
    after?: number;
    /** The engine takes only an answer for this once. */
    everyTime?: boolean;
    /** The user asked not to be asked again for changes of this kind. */
    remember?: boolean;
    /** Given when this card holds the box for that: the request has no other card. */
    onremember?: ((on: boolean) => void) | undefined;
    /** Called as the answer is sent; what it returns, once the answer was taken. */
    answering: (card: HTMLElement) => () => void;
  } = $props();

  const tool = $derived(toolInfo(call.tool));
  const hold = $derived(needsHold([call]));
  const rememberable = $derived(!everyTime && canRememberForTask([call]));
  const long = $derived(call.effects.length > 8);
  const paths = $derived(call.effects.flatMap((e) => [e.path, e.from, e.to]));
  const contents = $derived(call.contents);
  const command = $derived(call.risk === 'run' ? call.command : undefined);
  const extra = $derived(call.risk === 'external' ? call.extra : undefined);
  const external = $derived(call.risk === 'external' && !extra ? call.external : undefined);
  // Galamay's own question to another chat, not a tool of a server.
  const question = $derived(call.tool === 'chat.ask');
  const web = $derived(external?.server === WEB_SERVER ? webTarget(external.arguments) : null);
  const canListHost = $derived(
    web !== null &&
      listableHost(web.host) &&
      app.webSettings !== null &&
      app.webSettings.enabled &&
      !app.webSettings.allow_local &&
      !(web.reads ? [...app.webSettings.read_hosts, ...app.webSettings.write_hosts] : app.webSettings.write_hosts).includes(web.host),
  );
  // A screenshot of a window cannot be allowed until the user has picked the window here.
  const needsWindow = $derived(extra?.choose_window === true);
  const runFolder = $derived(call.effects.find((e) => e.op === 'run')?.path ?? null);
  // The summary is said only where it alone names something.
  const summarised = $derived(!command && !extra && !effectsSayAll(call));
  const name = $derived(visibleProse(nativePathsIn(say(call.summary), paths)));
  const denyLabel = $derived(after > 0 ? trn(after, 'Deny, skips {n} later step', 'Deny, skips {n} later steps') : tr('Deny'));
  let card = $state<HTMLElement | null>(null);
  const changedNote = $derived(app.changedNote(task, call.call_id));

  let listSeen = $state(false);
  let armed = $state(false);
  let sent = $state(false);
  let error = $state<string | null>(null);

  function markSeen(): void {
    if (listSeen) return;
    listSeen = true;
    onseen();
    setTimeout(() => {
      armed = true;
    }, ARM_DELAY_MS);
  }

  /** Ends not yet on screen: the card's, and one inside each box that scrolls. */
  let unseen = 0;

  /** An end that has to have been on screen before the buttons unlock. */
  function end(node: Element): { destroy(): void } {
    let done = false;
    unseen += 1;
    const watch = seen(node, () => {
      done = true;
      unseen -= 1;
      if (unseen === 0) markSeen();
    });
    return {
      destroy() {
        watch.destroy();
        if (!done) unseen -= 1;
      },
    };
  }

  const busy = $derived(app.busy.has(`decide:${task}`));
  const held = $derived(!armed || sent || busy);
  const locked = $derived(held || still.moved);
  const allowLocked = $derived(locked || needsWindow);

  /**
   * "Always allow ...": makes the rule from this command, then allows this
   * call once. If the rule cannot be made, nothing is decided.
   */
  async function always(anyArgs: boolean): Promise<void> {
    if (!still.holds() || locked) return;
    const r = await app.allowAlways(task, call, anyArgs);
    if (!r.ok) {
      if (r.error.code !== 'busy' && r.error.code !== 'changed') error = r.error.message;
      return;
    }
    await send(true);
  }

  /** Allows this call and lists its host for Auto mode, in the list the call needs. Only this window can change the lists. */
  async function allowHost(): Promise<void> {
    if (!still.holds() || locked || !web || !app.webSettings) return;
    const key = web.reads ? 'read_hosts' : 'write_hosts';
    const r = await app.setWebSettings({ [key]: [...app.webSettings[key], web.host] });
    if (!r.ok) {
      error = r.error.message;
      return;
    }
    await send(true);
  }

  async function answer(allow: boolean): Promise<void> {
    if (!still.holds() || locked) return;
    await send(allow);
  }

  /** The answer itself: also the last step of "Always allow", whose press was aimed at this call whatever moved since. */
  async function send(allow: boolean): Promise<void> {
    if (held || !card || (allow && needsWindow)) return;
    const answered = answering(card);
    const r = await app.decide(task, [call], allow, allow && remember && rememberable ? 'task' : 'once');
    if (r.ok) {
      sent = true;
      error = null;
      answered();
    } else if (r.error.code !== 'busy' && r.error.code !== 'changed') {
      // A changed request is reported by the app with the new request.
      error = r.error.message;
    }
  }
</script>

{#snippet changes(copy: string | undefined)}
  {#each call.effects as e, i (i)}
    <li class="effect">
      <!-- A commit's one effect names the repository, not a file. -->
      <span class="op sm strong">{call.tool === 'git.commit' ? tr('Commit in') : OP_WORDS[e.op]}</span>
      <span class="paths">
        {#if e.op === 'move' || e.op === 'copy'}
          <PathText value={e.from ?? ''} {copy} />
          <span class="muted sm">{tr('to')}</span>
          <PathText value={e.to ?? ''} {copy} />
        {:else}
          <PathText value={e.path ?? ''} {copy} />
        {/if}
      </span>
    </li>
  {:else}
    <li class="muted sm">{tr('The engine did not list the paths for this request.')}</li>
  {/each}
{/snippet}

{#if row}
<article class="card row" bind:this={card} tabindex="-1" aria-label={name} data-palette="approval" data-testid="approval-call" data-call={call.call_id} data-armed={armed} data-row>
  {#if changedNote}
    <Alert text={changedNote} kind="note" ondismiss={() => app.dismissChanged(task, call.call_id)} testid="request-changed" />
  {/if}
  <div class="row-main">
    <ul class="row-effects" data-testid="effects">{@render changes(undefined)}</ul>
    <div class="row-buttons">
      <button type="button" class="btn btn-accent" data-testid="allow" disabled={allowLocked} onclick={() => void answer(true)}>{allowLabel(call)}</button>
      <button type="button" class="btn btn-outline" data-testid="deny" disabled={locked} onclick={() => void answer(false)}>{denyLabel}</button>
    </div>
  </div>
  {#if call.reason !== row.reason}
    <p class="sm muted" data-testid="row-reason"><SafeText value={nativePathsIn(say(call.reason), paths)} max={400} /></p>
  {/if}
  {#if error}<Alert kind="failed" text={nativePathsIn(say(error), paths)} ondismiss={() => (error = null)} testid="approval-error" />{/if}
  {#if sent}<span class="muted sm" role="status">{tr('Answer sent.')}</span>{/if}
  <div class="end" aria-hidden="true" use:end></div>
</article>
{:else}
<article class="card call" bind:this={card} tabindex="-1" aria-label={name} data-palette="approval" data-testid="approval-call" data-call={call.call_id} data-armed={armed}>
  <header class="head">
    <span class="tool-glyph"><Glyph name={tool.glyph} size={16} /></span>
    <span class="strong sm tool">{tool.words}</span>
  </header>

  <div class="prompt raised">
    {#if changedNote}
      <Alert text={changedNote} kind="note" ondismiss={() => app.dismissChanged(task, call.call_id)} testid="request-changed" />
    {/if}
    {#if summarised}<p class="lg question" data-testid="approval-summary"><SafeText value={nativePathsIn(say(call.summary), paths)} max={400} /></p>{/if}

    {#if extra}
      <div class="change" data-testid="extra-section">
        <ExtraCallView {app} {task} {call} {end} />
        <div class="end" aria-hidden="true" use:end></div>
      </div>
    {:else if external}
      <div class="change" data-testid="external-call">
        <p class="sm strong" data-testid="external-warning">{question ? CHAT_SENTENCE : web ? WEB_SENTENCE : EXTERNAL_SENTENCE}</p>
        {#if !question}
          <dl class="facts sm">
            <div>
              <dt class="muted">{tr('Server')}</dt>
              <dd data-testid="external-server"><SafeText value={external.server} max={100} /></dd>
            </div>
            <div>
              <dt class="muted">{tr('Tool')}</dt>
              <dd data-testid="external-tool"><SafeText value={external.tool} max={200} /></dd>
            </div>
          </dl>
        {/if}
        <p class="strong sm">{question ? tr('The text to send') : tr('Arguments')}</p>
        <pre class="mono sm args" data-testid="external-arguments"><ExactText value={external.arguments} args={!question} /><span class="end" aria-hidden="true" use:end></span></pre>
        {#if !external.complete}<p class="sm strong" data-testid="external-incomplete">{tr('Not all of it is shown.')}</p>{/if}
        {#if external.read_only || external.destructive}
          <p class="sm muted">
            {external.read_only ? tr('The server says this tool only reads.') : ''}
            {external.destructive ? tr('The server says this tool may destroy something.') : ''} {tr('A server can be wrong about this.')}
          </p>
        {/if}
        <div class="end" aria-hidden="true" use:end></div>
      </div>
    {:else if command}
      <div class="change" data-testid="command-call">
        <CommandView {command} folder={runFolder} warning={COMMAND_SENTENCE} />
        <div class="end" aria-hidden="true" use:end></div>
      </div>
    {:else}
    <div class="change">
      {#if call.effects.length > 1}<p class="strong sm">{trn(call.effects.length, 'What will change ({n} item)', 'What will change ({n} items)')}</p>{/if}
      <ul class="effects" class:long data-testid="effects">
        {@render changes(tr('Copy the path'))}
        {#if long}<li class="end" aria-hidden="true" use:end></li>{/if}
      </ul>
      {#if contents}
        <p class="strong sm">{tr('Inside the folder')}</p>
        <p class="sm" data-testid="contents-counts">{folderContentsLine(contents)}</p>
        {#if !contents.complete}
          <p class="sm strong" data-testid="contents-incomplete">
            {tr('Galamay stopped counting before the end, so the folder holds more than this.')}
          </p>
        {/if}
        {#if contents.sample.length > 0}
          <ul class="effects" class:long={contents.sample.length > 8} data-testid="contents-sample">
            {#each contents.sample as entry, i (i)}
              <li><PathText value={entry} /></li>
            {/each}
            {#if contents.more > 0}
              <li class="muted sm" data-testid="contents-more">{trn(contents.more, 'and {n} more', 'and {n} more')}</li>
            {/if}
            {#if contents.sample.length > 8}<li class="end" aria-hidden="true" use:end></li>{/if}
          </ul>
        {/if}
      {/if}
      {#if call.content}<ContentView content={call.content} {end} />{/if}
      <div class="end" aria-hidden="true" use:end></div>
    </div>
    {/if}

    <!-- A command and a tool of a server say so in their own sentence above. -->
    {#if !call.reversible && !command && !external}<p class="sm strong" data-testid="cannot-undo">{tr('Cannot be undone')}</p>{/if}

    {#if error}<Alert kind="failed" text={nativePathsIn(say(error), paths)} ondismiss={() => (error = null)} testid="approval-error" />{/if}

    {#if rememberable && onremember}
      <label class="remember sm">
        <input type="checkbox" checked={remember} disabled={allowLocked} data-testid="remember-task" onchange={(e) => onremember(e.currentTarget.checked)} />
        <span>{REMEMBER_TEXT}</span>
      </label>
    {/if}

    <div class="buttons">
      {#if hold}
        <HoldButton
          label={allowLabel(call)}
          glyph={call.risk === 'delete' ? 'delete' : 'write'}
          disabled={allowLocked}
          testid="allow"
          onconfirm={() => void answer(true)}
        />
      {:else}
        <button type="button" class="btn btn-accent" data-testid="allow" disabled={allowLocked} onclick={() => void answer(true)}
          ><Glyph name="approve" size={16} /> {allowLabel(call)}</button
        >
      {/if}
      {#if canListHost && web}
        <button type="button" class="btn btn-outline" data-testid="allow-host" disabled={locked} onclick={() => void allowHost()}
          >{tr('Always allow {host}', { host: web.host })}</button
        >
      {/if}
      <button type="button" class="btn btn-outline" data-testid="deny" disabled={locked} onclick={() => void answer(false)}
        ><Glyph name="deny" size={16} />{` ${denyLabel}`}</button
      >
      {#if command && offer && (offer.exact || offer.any)}
        <div class="always" data-testid="always">
          <button type="button" class="btn btn-outline" data-testid="always-exact" disabled={locked || !offer.exact} onclick={() => void always(false)}
            >{RULE_WORDS.offerExact}</button
          >
          <button type="button" class="btn btn-outline" data-testid="always-any" disabled={locked || !offer.any} onclick={() => void always(true)}
            >{RULE_WORDS.offerAny}</button
          >
          <p class="sm muted" data-testid="always-note">{`${RULE_WORDS.offerNote} ${RULE_WORDS.anyWarning}`}</p>
        </div>
      {:else if command && offer}
        <p class="sm muted always-none" data-testid="always-none">
          {command.class === 'dangerous' ? RULE_WORDS.offerDangerous : RULE_WORDS.offerNone}
        </p>
      {/if}
      {#if sent}
        <span class="muted sm" role="status">{tr('Answer sent.')}</span>
      {:else if needsWindow}
        <span class="muted sm" data-testid="window-hint">{tr('Choose a window above to be able to allow this.')}</span>
      {:else if !armed}
        <span class="muted sm" data-testid="locked-hint"
          >{long ? tr('Scroll through the whole list to unlock the buttons.') : tr('Read what will change first.')}</span
        >
      {/if}
    </div>

    <!-- In Bypass nothing should ask, so a request says why without being opened. -->
    <details class="why sm" open={app.mode === 'bypass'} data-testid="why">
      <summary>{tr('Why')}</summary>
      <dl class="facts">
        <div>
          <dt class="muted">{tr('Why it asks')}</dt>
          <dd><SafeText value={nativePathsIn(say(call.reason), paths)} max={400} /></dd>
        </div>
        <div>
          <dt class="muted">{tr('Kind of change')}</dt>
          <dd>{kindOfChange(call)}</dd>
        </div>
        <div>
          <dt class="muted">{tr('Undo')}</dt>
          <dd>{call.reversible ? tr('Can be undone from History') : tr('Cannot be undone')}</dd>
        </div>
      </dl>
    </details>
  </div>
</article>
{/if}

<style>
  .row {
    display: grid;
    gap: var(--gm-space-2);
    padding: var(--gm-space-3) var(--gm-space-4);
  }

  .row-main {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3) var(--gm-space-4);
  }

  .row-effects {
    flex: 1 1 360px;
    list-style: none;
    margin: 0;
    padding: 0;
    min-width: 0;
  }

  .row-effects .op {
    min-width: 7.5rem;
  }

  .row-buttons {
    display: flex;
    gap: var(--gm-space-2);
  }

  .args {
    margin: 0;
    padding: var(--gm-space-3);
    max-height: 320px;
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
  }

  .call {
    display: grid;
    gap: var(--gm-space-2);
  }

  /* An answered card hands the focus to the next one. */
  .call:focus-visible,
  .row:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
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

  .prompt {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4) var(--gm-space-5);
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

  .effects {
    list-style: none;
    margin: 0;
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-sunk);
    border-radius: var(--gm-radius-sm);
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .effects.long {
    max-height: 340px;
    overflow-y: auto;
  }

  /* The path goes under its word where there is no room beside it. */
  .effect {
    display: flex;
    flex-wrap: wrap;
    gap: var(--gm-space-1) var(--gm-space-4);
    align-items: baseline;
  }

  .op {
    color: var(--gm-text-muted);
    min-width: 11rem;
  }

  .paths {
    display: grid;
    flex: 1 1 40ch;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .end {
    display: block;
    height: 1px;
  }

  .facts {
    margin: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .facts > div {
    display: grid;
    grid-template-columns: 150px minmax(0, 1fr);
    gap: var(--gm-space-4);
  }

  dd {
    margin: 0;
    min-width: 0;
  }

  .remember {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .always {
    flex-basis: 100%;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .always p,
  .always-none {
    flex-basis: 100%;
    margin: 0;
  }

  .why > summary {
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .why > summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
    padding-top: var(--gm-space-3);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }
</style>

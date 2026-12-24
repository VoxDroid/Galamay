<script lang="ts">
  // Settings, "Tool server": whether other programs on this computer may use
  // Galamay's file and command tools, where they reach it and who is
  // connected. It is not the control server. Only this window can turn it on,
  // make a new token or disconnect a program.
  import type { AppState } from '../lib/state.svelte.ts';
  import Alert from '../lib/components/Alert.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import Confirm from '../lib/components/Confirm.svelte';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import { refocus } from '../lib/focus.ts';
  import { TOOL_SERVER_WORDS, whenMs } from '../lib/text.ts';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  const server = $derived(app.toolServer);
  const busy = $derived(app.busy.has('tool-server'));
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let ask = $state<'on' | 'token' | null>(null);
  let box = $state<HTMLInputElement | null>(null);
  /** The token while the user looks at it; null while it is hidden. */
  let shown = $state<string | null>(null);
  /** The token hidden: the same number of dots whatever the token is. */
  const DOTS = '\u2022'.repeat(24);

  function clear(): void {
    error = null;
    note = null;
  }

  async function change(e: Event): Promise<void> {
    const input = e.currentTarget as HTMLInputElement;
    clear();
    if (input.checked) {
      input.checked = false;
      ask = 'on';
      return;
    }
    const r = await app.setToolServer(false);
    input.checked = server?.enabled ?? false;
    shown = null;
    // With a problem left, it is off now and could not be saved so.
    if (!r.ok) error = r.error.message;
    else if (!server?.problem) note = TOOL_SERVER_WORDS.turnedOff;
  }

  async function turnOn(): Promise<void> {
    const r = await app.setToolServer(true);
    ask = null;
    error = r.ok ? null : r.error.message;
    refocus(() => box);
  }

  async function token(): Promise<string | null> {
    clear();
    const r = await app.toolServerToken();
    if (r.ok) return r.token;
    error = r.error.message;
    return null;
  }

  async function toggleShown(): Promise<void> {
    shown = shown === null ? await token() : null;
  }

  async function newToken(): Promise<void> {
    clear();
    const r = await app.newToolServerToken();
    ask = null;
    shown = null;
    if (!r.ok) error = r.error.message;
  }

  async function newPort(): Promise<void> {
    clear();
    const r = await app.newToolServerPort();
    if (!r.ok) error = r.error.message;
  }

  async function disconnect(id: string): Promise<void> {
    clear();
    const r = await app.disconnectProgram(id);
    if (!r.ok) error = r.error.message;
  }
</script>

<fieldset class="boxes" data-testid="tool-server-settings">
  <legend class="display d1">{TOOL_SERVER_WORDS.legend}</legend>
  <label class="box">
    <input
      type="checkbox"
      data-testid="tool-server"
      bind:this={box}
      checked={server?.enabled ?? false}
      disabled={busy || !server || ask !== null}
      onchange={(e) => void change(e)}
    />
    <span>
      <span class="strong">{TOOL_SERVER_WORDS.label}</span>
      <span class="muted" data-testid="tool-server-help">{TOOL_SERVER_WORDS.help}</span>
    </span>
  </label>

  {#if server?.problem}
    <Alert kind="failed" text={say(server.problem)} testid="tool-server-problem" />
  {/if}
  {#if server?.enabled}
    {#if server.problem}
      {#if server.port_taken}
        <div class="actions">
          <button type="button" class="btn btn-outline" data-testid="tool-server-new-port" disabled={busy} onclick={() => void newPort()}
            >{TOOL_SERVER_WORDS.newPort}</button
          >
          <span class="muted sm">{TOOL_SERVER_WORDS.newPortNote}</span>
        </div>
      {/if}
    {:else if server.url}
      {@const url = server.url}
      <dl class="facts endpoint" data-testid="tool-server-endpoint">
        <div>
          <dt class="muted">{TOOL_SERVER_WORDS.address}</dt>
          <dd>
            <span class="mono untrusted-path" data-testid="tool-server-address">{url}</span>
            <CopyButton text={url} what={tr("Copy the tool server's address")} testid="tool-server-address-copy" />
          </dd>
        </div>
        <div>
          <dt class="muted">{TOOL_SERVER_WORDS.token}</dt>
          <dd>
            <span class="mono untrusted-path" data-testid="tool-server-token">{shown ?? DOTS}</span>
            <button
              type="button"
              class="text-btn sm"
              data-testid="tool-server-token-toggle"
              aria-pressed={shown !== null}
              onclick={() => void toggleShown()}>{shown === null ? tr('Show') : tr('Hide')}</button
            >
            <CopyButton text={token} what={tr("Copy the tool server's token")} testid="tool-server-token-copy" />
          </dd>
        </div>
      </dl>
      <p class="muted sm" data-testid="tool-server-add">{`${TOOL_SERVER_WORDS.add} ${TOOL_SERVER_WORDS.kept}`}</p>
    {/if}
    <!-- Also while it does not run: the taken port's text asks for it. -->
    <div>
      <button
        type="button"
        class="btn btn-outline"
        data-testid="tool-server-new-token"
        disabled={busy || ask !== null}
        onclick={() => {
          clear();
          ask = 'token';
        }}>{TOOL_SERVER_WORDS.newToken}</button
      >
    </div>

    <h3 class="sm strong programs-head">{TOOL_SERVER_WORDS.programs}</h3>
    {#if server.programs.length === 0}
      <p class="muted sm" data-testid="tool-server-none">{TOOL_SERVER_WORDS.none}</p>
    {:else}
      <ul class="programs" data-testid="tool-server-programs">
        {#each server.programs as p (p.id)}
          <li data-testid="tool-server-program">
            <div class="who">
              <ChatName chat={p.chat} />
              <p class="muted sm">{tr('Connected {since}. Last used {last}.', { since: whenMs(p.connected_at), last: whenMs(p.last_used_at) })}</p>
            </div>
            <button
              type="button"
              class="btn btn-outline"
              data-testid="tool-server-disconnect"
              disabled={busy}
              onclick={() => void disconnect(p.id)}>{TOOL_SERVER_WORDS.disconnect}</button
            >
          </li>
        {/each}
      </ul>
      <p class="muted sm">{TOOL_SERVER_WORDS.disconnectNote}</p>
    {/if}
  {/if}
</fieldset>
{#if ask === 'on'}
  <Confirm
    question={TOOL_SERVER_WORDS.onQuestion}
    confirmLabel={TOOL_SERVER_WORDS.onConfirm}
    {busy}
    testid="tool-server-on-confirm"
    onconfirm={() => void turnOn()}
    oncancel={() => {
      ask = null;
      refocus(() => box);
    }}
  >
    {TOOL_SERVER_WORDS.onDetail}
  </Confirm>
{:else if ask === 'token'}
  <Confirm
    question={TOOL_SERVER_WORDS.newTokenQuestion}
    confirmLabel={TOOL_SERVER_WORDS.newTokenConfirm}
    {busy}
    testid="tool-server-token-confirm"
    onconfirm={() => void newToken()}
    oncancel={() => (ask = null)}
  >
    {TOOL_SERVER_WORDS.newTokenDetail}
  </Confirm>
{/if}
{#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="tool-server-error" />{/if}
{#if note && !error}<Alert kind="note" text={note} ondismiss={() => (note = null)} testid="tool-server-note" />{/if}

<style>
  .boxes {
    border: 0;
    margin: var(--gm-space-4) 0 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
    max-width: 760px;
    min-width: 0;
  }

  .boxes legend {
    padding: 0;
    margin-bottom: var(--gm-space-3);
  }

  .box {
    display: flex;
    align-items: flex-start;
    gap: var(--gm-space-3);
    cursor: pointer;
  }

  .box > span {
    display: grid;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .facts {
    margin: 0;
    display: grid;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .facts > div {
    display: grid;
    grid-template-columns: 160px minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  dt,
  dd {
    margin: 0;
  }

  dd {
    min-width: 0;
  }

  .endpoint dd {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    column-gap: var(--gm-space-3);
  }

  .programs-head {
    margin: var(--gm-space-3) 0 0;
  }

  .programs {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
  }

  .programs li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-3);
    padding: var(--gm-space-3) 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .who {
    min-width: 0;
  }
</style>

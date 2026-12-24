<script lang="ts">
  // Each chat and what the AI may do in it: its access level and its plan
  // switch, and the groups of tools that are off. Only the user sets these, here; the AI can ask to enter plan
  // mode but never leave it, and nothing it sends can change a level.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { AccessLevel, ToolGroup } from '../lib/types.ts';
  import { ACCESS_LEVELS, ACCESS_WORDS, TOOL_GROUPS, accessLabel, toolsLine } from '../lib/access.ts';
  import { lastRequest } from '../lib/chat.ts';
  import ChatName from '../lib/components/ChatName.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { AWAY_WORDS, HELPER_WORDS, PROGRAM_ACCESS_WORDS, ROLE_WORDS, UPDATE_EXTENSION } from '../lib/text.ts';
  import { onMount } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  onMount(() => {
    void app.loadRoles();
    void app.loadUnattended();
  });

  const awayOf = (chat: string) => app.unattended?.away.find((a) => a.chat === chat);

  async function away(e: Event, chat: string): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    const r = await app.setAwayUpdates(chat, box.checked);
    error = r.ok ? null : r.error.message;
    box.checked = awayOf(chat) !== undefined;
  }

  const helpOf = (chat: string) => app.unattended?.helpers.find((h) => h.chat === chat);

  /** The chat whose switch for taking work was the first one ever turned on: told once where the text goes. */
  let told = $state<string | null>(null);

  async function mayAsk(e: Event, chat: string): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    const r = await app.setMayAsk(chat, box.checked);
    error = r.ok ? null : r.error.message;
    box.checked = helpOf(chat)?.may_ask ?? false;
  }

  async function takesWork(e: Event, chat: string): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    const first = app.unattended?.takes_told === false;
    const r = await app.setTakesWork(chat, box.checked);
    error = r.ok ? null : r.error.message;
    box.checked = helpOf(chat)?.takes ?? false;
    if (r.ok && box.checked && first) told = chat;
  }

  /** The roles to pick from, with the one the chat has when it was renamed or deleted since. */
  const names = (has: string | null): string[] => {
    const all = (app.roles ?? []).map((r) => r.name);
    return has === null || all.includes(has) ? all : [has, ...all];
  };

  async function role(e: Event, chat: string): Promise<void> {
    const select = e.currentTarget as HTMLSelectElement;
    const r = await app.setChatRole(chat, select.value === '' ? null : select.value);
    error = r.ok ? null : r.error.message;
    select.value = app.chatAccess.find((c) => c.chat.chat === chat)?.role ?? '';
  }

  async function level(e: Event, chat: string): Promise<void> {
    const select = e.currentTarget as HTMLSelectElement;
    const r = await app.setChatAccess(chat, select.value as AccessLevel);
    error = r.ok ? null : r.error.message;
    select.value = app.chatAccess.find((c) => c.chat.chat === chat)?.access ?? select.value;
  }

  async function tools(e: Event, chat: string, group: ToolGroup): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    const r = await app.setChatTools(chat, group, box.checked);
    error = r.ok ? null : r.error.message;
    box.checked = !(app.chatAccess.find((c) => c.chat.chat === chat)?.off ?? []).includes(group);
  }

  async function plan(e: Event, chat: string): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    const r = await app.setPlanMode(chat, box.checked);
    error = r.ok ? null : r.error.message;
    box.checked = app.chatAccess.find((c) => c.chat.chat === chat)?.plan ?? false;
  }
</script>

{#if app.chatAccess.length > 0}
  <h2 class="display d1 sub">{ACCESS_WORDS.chatsHeading}</h2>
  <p class="muted sm lead">{ACCESS_WORDS.chatsLead}</p>
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="chat-access-error" />{/if}
  <ul class="chats" data-testid="chat-access">
    {#each app.chatAccess as c (c.chat.chat)}
      {@const id = c.chat.chat}
      {@const busy = app.busy.has(`access:${id}`)}
      {@const program = c.chat.site === 'program'}
      {@const last = lastRequest(app.history, c.chat)}
      {@const helper = helpOf(id)}
      <li class="row" data-testid="chat-access-row" data-plan={c.plan} data-level={c.access}>
        <p class="who"><ChatName chat={c.chat} /></p>
        {#if last}<p class="last sm untrusted" data-testid="chat-last-request" title={last.full}><span class="muted">{HELPER_WORDS.last}</span>{` ${last.text}`}</p>{/if}
        <div class="controls">
          {#if !program && names(c.role ?? null).length > 0}
            <label class="level">
              <span class="muted sm">{ROLE_WORDS.pick}</span>
              <span class="select"
                ><select data-testid="chat-role" disabled={busy || id === ''} onchange={(e) => void role(e, id)}>
                  <option value="" selected={!c.role}>{ROLE_WORDS.noRole}</option>
                  {#each names(c.role ?? null) as n (n)}
                    <option {...{ value: n }} selected={n === c.role}>{n}</option>
                  {/each}
                </select></span
              >
            </label>
          {/if}
          <label class="level">
            <span class="muted sm">{tr('Access')}</span>
            <span class="select"
              ><select data-testid="chat-level" disabled={busy || id === ''} onchange={(e) => void level(e, id)}>
                {#each ACCESS_LEVELS as l (l.value)}
                  <option {...{ value: l.value }} selected={l.value === c.access}>{l.label}</option>
                {/each}
              </select></span
            >
          </label>
          {#if !program}
            <label class="plan sm">
              <input type="checkbox" data-testid="chat-plan" checked={c.plan} disabled={busy || id === ''} onchange={(e) => void plan(e, id)} />
              <span>{ACCESS_WORDS.planLabel}</span>
            </label>
            <label class="plan sm">
              <input type="checkbox" data-testid="chat-away" checked={awayOf(id) !== undefined} disabled={app.unattended === null || app.busy.has(`away:${id}`) || id === ''} onchange={(e) => void away(e, id)} />
              <span>{AWAY_WORDS.label}</span>
            </label>
            <label class="plan sm">
              <input type="checkbox" data-testid="chat-may-ask" checked={helpOf(id)?.may_ask ?? false} disabled={app.unattended === null || app.busy.has(`may-ask:${id}`) || id === ''} onchange={(e) => void mayAsk(e, id)} />
              <span>{HELPER_WORDS.ask}</span>
            </label>
            <label class="plan sm">
              <input type="checkbox" data-testid="chat-takes-work" checked={helpOf(id)?.takes ?? false} disabled={app.unattended === null || app.busy.has(`takes-work:${id}`) || id === ''} onchange={(e) => void takesWork(e, id)} />
              <span>{HELPER_WORDS.takes}</span>
            </label>
          {/if}
        </div>
        {#if awayOf(id)}
          <p class="muted sm" data-testid="chat-away-note">{app.unattended?.update_extension ? UPDATE_EXTENSION : awayOf(id)?.resting ? AWAY_WORDS.resting : AWAY_WORDS.on}</p>
        {/if}
        {#if told === id}<Alert kind="note" text={HELPER_WORDS.told} ondismiss={() => (told = null)} testid="chat-takes-told" />{/if}
        {#if helper}
          <p class="muted sm" data-testid="chat-name-note">{HELPER_WORDS.named(helper.name)}</p>
        {/if}
        {#if c.asked}
          <p class="sm" data-testid="chat-asked-note">{HELPER_WORDS.asked(accessLabel(c.asked))}</p>
        {/if}
        <p class="muted sm" data-testid="chat-access-note">
          {#if program}{c.own ? PROGRAM_ACCESS_WORDS.own : PROGRAM_ACCESS_WORDS.starts}{:else if c.plan}{ACCESS_WORDS.planOn}{:else if c.own}{tr('Set by you for this chat.')}{:else}{tr('Follows the level of new chats.')}{/if}
        </p>
        <details class="tools sm" data-testid="chat-tools">
          <summary data-testid="chat-tools-line">{toolsLine(c.off ?? [])}</summary>
          <fieldset disabled={busy || id === ''}>
            <legend class="muted">{ACCESS_WORDS.toolsHelp}</legend>
            <div class="groups">
              {#each TOOL_GROUPS as g (g.value)}
                <label class="group">
                  <input
                    type="checkbox"
                    data-testid={`chat-tools-${g.value}`}
                    checked={!(c.off ?? []).includes(g.value)}
                    onchange={(e) => void tools(e, id, g.value)}
                  />
                  <span><span class="name">{g.label}</span> <span class="muted">{g.detail}</span></span>
                </label>
              {/each}
            </div>
          </fieldset>
        </details>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .sub {
    margin-top: var(--gm-space-5);
  }

  .lead {
    max-width: 760px;
  }

  .chats {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
  }

  .row {
    display: grid;
    gap: var(--gm-space-2);
    padding: var(--gm-space-3) 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
    min-width: 0;
  }

  .who {
    min-width: 0;
  }

  .last {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-5);
  }

  .tools > summary {
    display: flex;
    align-items: center;
    width: fit-content;
    max-width: 100%;
    min-height: var(--gm-hit-min);
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
    text-decoration-thickness: 1px;
  }

  fieldset {
    margin: 0;
    padding: 0 0 var(--gm-space-3);
    border: 0;
    min-width: 0;
  }

  legend {
    max-width: 760px;
    padding: 0;
  }

  .groups {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 17rem), 1fr));
    gap: var(--gm-space-3) var(--gm-space-5);
    margin-top: var(--gm-space-2);
  }

  .group {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
    min-height: var(--gm-hit-min);
  }

  .group .name {
    display: block;
    font-weight: var(--gm-weight-strong);
  }

  .level,
  .plan {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }
</style>

<script lang="ts">
  // Each chat and what the AI may do in it: its access level and its plan
  // switch. Only the user sets these, here; the AI can ask to enter plan
  // mode but never leave it, and nothing it sends can change a level.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { AccessLevel } from '../lib/types.ts';
  import { ACCESS_LEVELS, ACCESS_WORDS } from '../lib/access.ts';
  import ChatName from '../lib/components/ChatName.svelte';
  import Alert from '../lib/components/Alert.svelte';

  let { app }: { app: AppState } = $props();

  let error = $state<string | null>(null);

  async function level(e: Event, chat: string): Promise<void> {
    const select = e.currentTarget as HTMLSelectElement;
    const r = await app.setChatAccess(chat, select.value as AccessLevel);
    error = r.ok ? null : r.error.message;
    select.value = app.chatAccess.find((c) => c.chat.chat === chat)?.access ?? select.value;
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
  {#if error}<Alert kind="failed" text={error} ondismiss={() => (error = null)} testid="chat-access-error" />{/if}
  <ul class="chats" data-testid="chat-access">
    {#each app.chatAccess as c (c.chat.chat)}
      {@const id = c.chat.chat}
      {@const busy = app.busy.has(`access:${id}`)}
      <li class="row" data-testid="chat-access-row" data-plan={c.plan} data-level={c.access}>
        <p class="who"><ChatName chat={c.chat} /></p>
        <div class="controls">
          <label class="level">
            <span class="muted sm">Access</span>
            <span class="select"
              ><select data-testid="chat-level" disabled={busy || id === ''} onchange={(e) => void level(e, id)}>
                {#each ACCESS_LEVELS as l (l.value)}
                  <option value={l.value} selected={l.value === c.access}>{l.label}</option>
                {/each}
              </select></span
            >
          </label>
          <label class="plan sm">
            <input type="checkbox" data-testid="chat-plan" checked={c.plan} disabled={busy || id === ''} onchange={(e) => void plan(e, id)} />
            <span>{ACCESS_WORDS.planLabel}</span>
          </label>
        </div>
        <p class="muted sm" data-testid="chat-access-note">
          {#if c.plan}{ACCESS_WORDS.planOn}{:else if c.own}Set by you for this chat.{:else}Follows the level of new chats.{/if}
        </p>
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

  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--gm-space-5);
  }

  .level,
  .plan {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }
</style>

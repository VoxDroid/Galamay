<script lang="ts">
  // A chat at work: what was asked, how far it is, what happens this second,
  // the programs it left running, and Stop. One such card for each chat, so
  // two chats on two sites stay apart.
  import type { AppState } from '../lib/state.svelte.ts';
  import { instructionUseFor, todoListFor, type ChatGroup } from '../lib/chat.ts';
  import { SITE_MODE_WORDS } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import ChatName from '../lib/components/ChatName.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import InstructionUseView from '../lib/components/InstructionUseView.svelte';
  import LiveLine from '../lib/components/LiveLine.svelte';
  import ProgramLine from '../lib/components/ProgramLine.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import SiteCheck from '../lib/components/SiteCheck.svelte';
  import TodoListView from '../lib/components/TodoListView.svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app, group: g }: { app: AppState; group: ChatGroup } = $props();

  const todo = $derived(todoListFor(app.todoLists, g.chat));
  /** The task the list stands under. One that an ended task left says nothing about these. */
  const listed = $derived(todo === null ? undefined : todo.task == null ? g.rows[0]?.task : todo.task);
  const uses = $derived(instructionUseFor(app.instructionUses, g.chat));
  const model = $derived(app.chatOf(g.tab)?.chat.model ?? g.chat?.model ?? null);
  const pageMode = $derived(app.chatOf(g.tab)?.mode ?? null);
  const programs = $derived(app.runningProcesses.filter((p) => g.rows.some((r) => r.task === p.task) || (g.chat?.chat && p.chat === g.chat.chat)));
  let error = $state<string | null>(null);

  async function stop(task: string): Promise<void> {
    const r = await app.stopTask(task);
    error = r.ok ? null : r.error.message;
  }
</script>

<li class="chat card" data-testid="live-chat" data-palette={g.rows.every((r) => r.state === 'paused') ? 'paused' : g.rows.some((r) => r.state === 'waiting_approval') ? 'approval' : 'running'}>
  <p class="who sm">
    <ChatName chat={g.chat} tab={g.tab} />
    {#if pageMode}<span class="muted" data-testid="chat-mode">{SITE_MODE_WORDS[pageMode]}</span>{/if}
    {#if model}<span class="muted" data-testid="chat-model"><SafeText value={model} max={60} oneLine /></span>{/if}
  </p>
  <SiteCheck {app} tab={g.tab} place="status" />
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} />{/if}
  {#each g.rows as t (t.task)}
    <div class="task" data-testid="live-task">
      <div class="head">
        <h2 class="goal lg strong">
          {#if t.goal}<SafeText value={t.goal} max={220} oneLine />{:else}<span class="muted">{tr('No request was recorded')}</span>{/if}
        </h2>
        <button type="button" class="btn btn-outline" data-testid="live-stop" disabled={app.busy.has(`stop:${t.task}`)} onclick={() => void stop(t.task)}
          ><Glyph name="stop" size={16} /> {tr('Stop')}</button
        >
      </div>
      {#if todo && t.task === listed}<TodoListView list={todo} live={t.state !== 'paused'} />{/if}
      <LiveLine {app} row={t} />
    </div>
  {/each}
  {#if programs.length > 0}
    <div>
      <h3 class="xs muted">{tr('Running programs')}</h3>
      <ul class="programs" data-testid="live-programs">
        {#each programs as p (p.id)}<ProgramLine {app} program={p} />{/each}
      </ul>
    </div>
  {/if}
  {#if uses}<InstructionUseView use={uses} />{/if}
</li>

<style>
  .chat {
    /* From the list to the edge of the card, where its arm comes from. */
    --todo-reach: calc(var(--gm-space-6) + var(--gm-spine-width));
    display: grid;
    gap: var(--gm-space-4);
    padding: var(--gm-space-5) var(--gm-space-6) var(--gm-space-5) calc(var(--gm-space-6) + var(--gm-spine-width));
  }

  .who {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--gm-space-4);
    min-width: 0;
  }

  .task {
    display: grid;
    gap: var(--gm-space-4);
    min-width: 0;
  }

  .task + .task {
    padding-top: var(--gm-space-4);
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--gm-space-5);
  }

  .goal {
    margin: 0;
    min-width: 0;
    padding-top: calc((var(--gm-hit-min) - var(--gm-leading-lg)) / 2);
    text-wrap: pretty;
  }

  h3 {
    margin: 0;
  }

  .programs {
    list-style: none;
    margin: 0;
    padding: 0;
  }
</style>

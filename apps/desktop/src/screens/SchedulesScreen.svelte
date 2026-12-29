<script lang="ts">
  // Messages Galamay sends into a chat at a set time (protocol section 12).
  // Only this window makes or changes them. They stand under Running as one
  // section (`inline`), and as a page of their own, which a notification
  // opens.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ChatAccess, ScheduleInfo, When } from '../lib/types.ts';
  import ChatName from '../lib/components/ChatName.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import { chatWords } from '../lib/chat.ts';
  import { SCHEDULE_WORDS as WORDS, UPDATE_EXTENSION, WEEKDAYS, lastRunWords, scheduleWords, whenMs } from '../lib/text.ts';
  import { onMount, tick } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app, inline = false }: { app: AppState; inline?: boolean } = $props();

  let error = $state<string | null>(null);
  /** The schedule the form changes, or null for a new one; undefined while it is closed. */
  let editing = $state<string | null | undefined>(undefined);
  /** The schedule "Remove" was pressed on once. */
  let removing = $state<string | null>(null);
  let name = $state('');
  let chat = $state('');
  let source = $state<'text' | 'prompt'>('text');
  let text = $state('');
  let prompt = $state('');
  let kind = $state<When['kind']>('days');
  let at = $state('');
  let days = $state<number[]>([1, 2, 3, 4, 5, 6, 7]);
  let time = $state('09:00');
  let hours = $state(4);
  let nameField = $state<HTMLInputElement | null>(null);

  const schedules = $derived(app.unattended?.schedules ?? []);
  const prompts = $derived(app.prompts ?? []);
  const busy = $derived(app.busy.has('schedules'));

  const key = (site: string, id: string): string => JSON.stringify([site, id]);
  /** Whether a message can be sent into it: a chat of a site, not a connected program. */
  const reachable = (c: ChatAccess): c is ChatAccess & { chat: { site: string } } => c.chat.chat !== '' && Boolean(c.chat.site) && c.chat.site !== 'program';
  /** The chats a message can go to: those Galamay knows, and the one being changed. */
  const chats = $derived.by(() => {
    const list: { key: string; label: ChatAccess['chat'] }[] = app.chatAccess
      .filter(reachable)
      .map((c) => ({ key: key(c.chat.site, c.chat.chat), label: c.chat }));
    const own = schedules.find((s) => s.id === editing)?.chat;
    if (own && !list.some((c) => c.key === key(own.site ?? '', own.chat))) list.push({ key: key(own.site ?? '', own.chat), label: own });
    return list;
  });

  const complete = $derived(
    name.trim() !== '' &&
      chats.some((c) => c.key === chat) &&
      (source === 'text' ? text.trim() !== '' : prompt !== '') &&
      (kind === 'once' ? at !== '' : kind === 'days' ? time !== '' && days.length > 0 : Number.isInteger(hours) && hours >= 1 && hours <= 24),
  );

  onMount(() => {
    void app.loadUnattended();
    void app.loadPrompts();
  });

  async function edit(s: ScheduleInfo | null): Promise<void> {
    error = null;
    removing = null;
    editing = s?.id ?? null;
    name = s?.name ?? '';
    const openNow = app.chatAccess.filter(reachable).find((c) => c.open)?.chat;
    chat = s ? key(s.chat.site ?? '', s.chat.chat) : openNow ? key(openNow.site, openNow.chat) : (chats[0]?.key ?? '');
    source = s?.prompt ? 'prompt' : 'text';
    text = s?.text ?? '';
    prompt = s?.prompt ?? '';
    const w: When = s?.when ?? { kind: 'days', days: [1, 2, 3, 4, 5, 6, 7], time: '09:00' };
    kind = w.kind;
    at = w.kind === 'once' ? w.at : '';
    days = w.kind === 'days' ? [...w.days] : [1, 2, 3, 4, 5, 6, 7];
    time = w.kind === 'days' ? w.time : '09:00';
    hours = w.kind === 'hours' ? w.hours : 4;
    await tick();
    nameField?.focus();
  }

  function day(d: number, on: boolean): void {
    days = on ? [...days.filter((x) => x !== d), d].sort((a, b) => a - b) : days.filter((x) => x !== d);
  }

  async function save(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const to = chats.find((c) => c.key === chat)?.label;
    if (!to) return;
    error = null;
    const when: When = kind === 'once' ? { kind, at } : kind === 'days' ? { kind, days: [...days], time } : { kind, hours };
    const r = await app.saveSchedule({
      id: editing ?? null,
      name: name.trim(),
      text: source === 'text' ? text.replace(/\r\n?/g, '\n').trimEnd() : null,
      prompt: source === 'prompt' ? prompt : null,
      site: to.site ?? '',
      chat: to.chat,
      when,
    });
    if (r.ok) editing = undefined;
    else error = r.error.message;
  }

  async function act(run: Promise<{ ok: true } | { ok: false; error: { message: string } }>): Promise<void> {
    error = null;
    removing = null;
    const r = await run;
    if (!r.ok) error = r.error.message;
  }

  async function remove(s: ScheduleInfo): Promise<void> {
    if (removing !== s.id) {
      removing = s.id;
      return;
    }
    if (editing === s.id) editing = undefined;
    await act(app.removeSchedule(s.id));
  }
</script>

<section aria-labelledby="schedules-title" class="screen" data-testid="schedules">
  {#if inline}
    <h2 id="schedules-title" class="display d1">{WORDS.section}</h2>
  {:else}
    <div>
      <button type="button" class="text-btn" data-testid="schedules-back" onclick={() => (app.screen = 'processes')}><span class="left"><Glyph name="expand" size={16} /></span>{` ${tr('Running')}`}</button>
    </div>
    <h1 id="schedules-title" class="display d2">{WORDS.title}</h1>
  {/if}
  <!-- Under Running the rules are said where they matter: beside the form. -->
  {#if !inline || editing !== undefined}
    <p class="explain">{WORDS.explain}</p>
    <p class="explain sm muted">{WORDS.limits}</p>
  {/if}
  {#if app.unattended?.update_extension}<Alert kind="failed" text={UPDATE_EXTENSION} testid="schedules-update-extension" />{/if}
  {#if app.unattendedError}<Alert kind="failed" text={say(app.unattendedError)} testid="schedules-load-error" />{/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="schedules-error" />{/if}

  {#if app.unattended !== null && schedules.length === 0}
    {#if !inline}<p class="muted" data-testid="schedules-empty">{WORDS.none}</p>{/if}
  {:else if schedules.length > 0}
    <ul class="list">
      {#each schedules as s (s.id)}
        {@const acting = app.busy.has(`schedule:${s.id}`)}
        <li class="card schedule" data-testid="schedule-row" data-id={s.id} data-paused={s.paused}>
          <p class="head"><span class="strong"><SafeText value={s.name} max={70} oneLine /></span> <span class="sm"><ChatName chat={s.chat} /></span></p>
          <p class="sm text">
            {#if s.prompt}<span class="mono">{`/${s.prompt}`}</span>{:else}<SafeText value={s.text ?? ''} max={200} />{/if}
          </p>
          <p class="sm" data-testid="schedule-when">
            {scheduleWords(s.when)}{#if !s.paused && s.next}<span class="muted">{tr(', next {time}', { time: whenMs(s.next) })}</span>{/if}
          </p>
          {#if s.paused}<p class="sm" data-testid="schedule-paused">{s.failures >= 3 ? WORDS.pausedByFailures : WORDS.paused}</p>{/if}
          {#if s.waiting}<p class="sm" data-testid="schedule-waiting" role="status">{tr('Waiting: {waiting}.', { waiting: say(s.waiting) })}</p>{/if}
          {#if s.last}<p class="sm muted" data-testid="schedule-last">{lastRunWords(s.last)}</p>{/if}
          {#if !s.chat_open}<p class="sm muted" data-testid="schedule-closed">{WORDS.notOpen}</p>{/if}
          {#if s.prompt && app.prompts !== null && !prompts.some((p) => p.name === s.prompt)}<p class="sm">{WORDS.gone(s.prompt)}</p>{/if}
          <div class="actions">
            <button type="button" class="text-btn sm" data-testid="schedule-run" aria-label={`${WORDS.runNow}: ${s.name}`} disabled={acting} onclick={() => void act(app.runScheduleNow(s.id))}>{WORDS.runNow}</button>
            <button type="button" class="text-btn sm" data-testid="schedule-pause" aria-label={`${s.paused ? WORDS.goOn : WORDS.pause}: ${s.name}`} disabled={acting} onclick={() => void act(app.pauseSchedule(s.id, !s.paused))}
              >{s.paused ? WORDS.goOn : WORDS.pause}</button
            >
            <button type="button" class="text-btn sm" data-testid="schedule-edit" aria-label={tr('Edit {name}', { name: s.name })} disabled={acting || busy} onclick={() => void edit(s)}>{tr('Edit')}</button>
            <button type="button" class="text-btn sm" data-testid="schedule-remove" aria-label={`${removing === s.id ? WORDS.sure : tr('Remove')}: ${s.name}`} disabled={acting} onclick={() => void remove(s)}
              >{removing === s.id ? WORDS.sure : tr('Remove')}</button
            >
          </div>
        </li>
      {/each}
    </ul>
  {/if}

  {#if editing === undefined}
    {#if app.chatAccess.length === 0}<p class="sm muted" data-testid="schedules-no-chat">{WORDS.noChat}</p>{/if}
    <div>
      <button type="button" class="btn btn-outline" data-testid="schedule-add" disabled={app.unattended === null || app.chatAccess.length === 0 || busy} onclick={() => void edit(null)}>{WORDS.add}</button>
    </div>
  {:else}
    <form class="card form" novalidate onsubmit={(e) => void save(e)} data-testid="schedule-form">
      {#if app.unattended && !app.unattended.told}<p class="strong" data-testid="schedules-sites">{WORDS.sites}</p>{/if}
      <label>
        <span class="strong">{WORDS.name}</span>
        <input type="text" maxlength="64" autocomplete="off" bind:this={nameField} bind:value={name} data-testid="schedule-name" />
      </label>
      <label>
        <span class="strong">{WORDS.chat}</span>
        <span class="select"
          ><select bind:value={chat} data-testid="schedule-chat">
            {#each chats as c (c.key)}
              <option {...{ value: c.key }}>{chatWords(c.label).full}</option>
            {/each}
          </select></span
        >
      </label>
      <fieldset>
        <legend class="strong">{WORDS.source}</legend>
        <label class="pick"><input type="radio" value="text" bind:group={source} data-testid="schedule-source-text" /> <span>{WORDS.ownText}</span></label>
        <label class="pick"><input type="radio" value="prompt" bind:group={source} data-testid="schedule-source-prompt" /> <span>{WORDS.savedPrompt}</span></label>
      </fieldset>
      {#if source === 'text'}
        <label>
          <span class="strong">{WORDS.text}</span>
          <textarea rows="6" maxlength="7800" bind:value={text} data-testid="schedule-text"></textarea>
        </label>
      {:else}
        <label>
          <span class="strong">{WORDS.prompt}</span>
          <span class="select"
            ><select bind:value={prompt} data-testid="schedule-prompt">
              <option value="" disabled>{prompts.length === 0 ? WORDS.noPrompts : WORDS.prompt}</option>
              {#each prompts as p (p.name)}
                <option {...{ value: p.name }}>{`/${p.name}`}</option>
              {/each}
            </select></span
          >
          <span class="sm muted">{WORDS.promptHelp}</span>
        </label>
      {/if}
      <fieldset>
        <legend class="strong">{WORDS.when}</legend>
        <label class="pick"><input type="radio" value="once" bind:group={kind} data-testid="schedule-once" /> <span>{WORDS.once}</span></label>
        <label class="pick"><input type="radio" value="days" bind:group={kind} data-testid="schedule-days" /> <span>{WORDS.days}</span></label>
        <label class="pick"><input type="radio" value="hours" bind:group={kind} data-testid="schedule-hours" /> <span>{WORDS.hours}</span></label>
      </fieldset>
      {#if kind === 'once'}
        <label>
          <span class="strong">{WORDS.at}</span>
          <input type="datetime-local" bind:value={at} data-testid="schedule-at" />
        </label>
      {:else if kind === 'days'}
        <div class="week">
          {#each WEEKDAYS as label, i (label)}
            <label class="pick"><input type="checkbox" checked={days.includes(i + 1)} data-testid="schedule-day-{i + 1}" onchange={(e) => day(i + 1, e.currentTarget.checked)} /> <span>{label}</span></label>
          {/each}
        </div>
        <label>
          <span class="strong">{WORDS.time}</span>
          <input type="time" bind:value={time} data-testid="schedule-time" />
        </label>
      {:else}
        <label>
          <span class="strong">{WORDS.every}</span>
          <input type="number" min="1" max="24" step="1" inputmode="numeric" bind:value={hours} data-testid="schedule-every" />
        </label>
      {/if}
      <p class="sm muted">{WORDS.timeHelp}</p>
      <div class="actions">
        <button type="submit" class="btn btn-ink" data-testid="schedule-save" disabled={busy || !complete}>{tr('Save')}</button>
        <button type="button" class="btn btn-outline" data-testid="schedule-cancel" onclick={() => (editing = undefined)}>{tr('Cancel')}</button>
      </div>
    </form>
  {/if}
</section>

<style>
  .screen {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--gm-space-4);
  }

  .left {
    display: inline-grid;
    transform: rotate(90deg);
  }

  .explain {
    max-width: 760px;
  }

  .list {
    display: grid;
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .schedule {
    display: grid;
    gap: var(--gm-space-1);
    min-width: 0;
  }

  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .text {
    white-space: pre-line;
    overflow-wrap: anywhere;
  }

  .actions,
  .week,
  fieldset {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-4);
  }

  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }

  legend {
    padding: 0;
    margin-bottom: var(--gm-space-1);
  }

  .pick {
    display: flex;
    align-items: center;
    gap: var(--gm-space-2);
    min-height: var(--gm-hit-min);
  }

  .form {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
  }

  .form > label {
    display: grid;
    gap: var(--gm-space-1);
  }

  .form > label > input {
    max-width: 320px;
  }

  .select {
    max-width: 100%;
    width: fit-content;
  }
</style>

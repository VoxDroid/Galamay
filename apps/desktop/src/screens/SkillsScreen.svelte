<script lang="ts">
  // Skills: folders of text instructions the AI can read when a task fits.
  // The AI is told only each skill's name and one line; it reads the rest
  // on request. Each skill's words are the skill's own, so they are shown
  // as text only. A skill that cannot be used is listed with the reason.
  import type { AppState } from '../lib/state.svelte.ts';
  import SafeText from '../lib/components/SafeText.svelte';
  import PathText from '../lib/components/PathText.svelte';
  import Alert from '../lib/components/Alert.svelte';
  import PromptsBlock from './PromptsBlock.svelte';
  import RolesBlock from './RolesBlock.svelte';
  import CommandsBlock from './CommandsBlock.svelte';
  import HooksBlock from './HooksBlock.svelte';
  import { SKILL_WORDS } from '../lib/text.ts';
  import { onMount } from 'svelte';
  import { say, tr, trn } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  onMount(() => {
    void app.loadSkills();
  });

  let error = $state<string | null>(null);
  const skills = $derived(app.skills ?? []);
  const busy = $derived(app.busy.has('workstyle'));

  async function change(e: Event, name: string): Promise<void> {
    const box = e.currentTarget as HTMLInputElement;
    error = null;
    const r = await app.setSkillOn(name, box.checked);
    box.checked = !(app.workstyleSettings?.disabled_skills ?? []).includes(name);
    if (!r.ok) error = r.error.message;
  }

  async function open(run: () => ReturnType<AppState['openSkillsFolder']>): Promise<void> {
    error = null;
    const r = await run();
    if (!r.ok) error = r.error.message;
  }
</script>

<section aria-labelledby="skills-title" class="screen" data-testid="skills">
  <h1 id="skills-title" class="display d2">{tr('Skills')}</h1>
  <p class="lg explain">{SKILL_WORDS.explain}</p>
  <p class="sm explain" data-testid="skills-trust">{SKILL_WORDS.trust}</p>

  {#if app.skillsError}<Alert kind="failed" text={say(app.skillsError)} testid="skills-load-error" />{/if}
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="skills-error" />{/if}

  <div class="actions">
    <button type="button" class="btn btn-outline" data-testid="skills-open-folder" disabled={app.busy.has('open-skills')} onclick={() => void open(() => app.openSkillsFolder())}
      >{tr('Open the skills folder')}</button
    >
    <span class="sm muted">{SKILL_WORDS.where}</span>
  </div>

  {#if app.skills !== null && skills.length === 0}
    <p class="muted" data-testid="skills-empty">{SKILL_WORDS.none}</p>
  {:else}
    <ul class="list" data-testid="skill-list">
      {#each skills as s (s.folder)}
        <li class="card skill reach" data-testid="skill-row" data-name={s.name} data-broken={s.broken}>
          <div class="head">
            <span class="strong"><SafeText value={s.name} max={80} oneLine /></span>
            <span class="sm muted" data-testid="skill-source">{s.source === 'user' ? SKILL_WORDS.userSource : SKILL_WORDS.projectSource}</span>
            {#if s.broken}<span class="sm" data-testid="skill-state">{SKILL_WORDS.broken}</span>{/if}
          </div>
          {#if s.description}<p class="sm"><SafeText value={s.description} max={300} oneLine /></p>{/if}
          {#if s.problem}<p class="sm muted" data-testid="skill-problem"><SafeText value={say(s.problem)} max={400} /></p>{/if}
          <p class="sm muted"><PathText value={s.folder} /></p>
          <div class="actions">
            {#if !s.broken}
              <label class="box sm">
                <input
                  type="checkbox"
                  data-testid="skill-on"
                  checked={s.enabled}
                  disabled={busy || app.workstyleSettings === null}
                  onchange={(e) => void change(e, s.name)}
                />
                <span>{SKILL_WORDS.on}</span>
              </label>
            {/if}
            <button
              type="button"
              class="text-btn sm"
              data-testid="skill-open"
              disabled={app.busy.has(`open-skill:${s.folder}`)}
              onclick={() => void open(() => app.openSkillFolder(s.folder))}>{tr('Open folder')}</button
            >
          </div>
        </li>
      {/each}
    </ul>
    {#if skills.length > 0}<p class="sm muted">{trn(skills.length, '{n} skill folder found.', '{n} skill folders found.')}</p>{/if}
  {/if}

  <hr class="hair" />
  <PromptsBlock {app} />

  <hr class="hair" />
  <RolesBlock {app} />

  <hr class="hair" />
  <CommandsBlock {app} />

  <hr class="hair" />
  <HooksBlock {app} />
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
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

  .skill {
    display: grid;
    gap: var(--gm-space-3);
  }

  .head,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--gm-space-4);
  }

  .box {
    display: flex;
    align-items: baseline;
    gap: var(--gm-space-2);
    cursor: pointer;
  }
</style>

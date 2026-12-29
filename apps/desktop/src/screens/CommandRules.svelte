<script lang="ts">
  // The Auto allow-list, on Settings, Permissions: the rules that let one program,
  // with chosen arguments, run in Auto mode without asking. Only this screen
  // and the approval of a command make a rule; nothing the AI sends can.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { RuleScope } from '../lib/types.ts';
  import Alert from '../lib/components/Alert.svelte';
  import SafeText from '../lib/components/SafeText.svelte';
  import { RULE_WORDS, ruleText } from '../lib/text.ts';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  let program = $state('');
  let scope = $state<RuleScope>('exact');
  let args = $state('');
  let error = $state<string | null>(null);
  const busy = $derived(app.busy.has('rules'));
  const ready = $derived(app.safetySettings !== null);

  function argList(): string[] {
    return scope === 'any' || args.trim() === '' ? [] : args.replaceAll('\r', '').split('\n');
  }

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    if (busy) return;
    const r = await app.addCommandRule({ program, scope, args: argList() });
    if (r.ok) {
      error = null;
      program = '';
      args = '';
      scope = 'exact';
    } else {
      error = r.error.message;
    }
  }

  async function remove(id: string): Promise<void> {
    const r = await app.removeCommandRule(id);
    error = r.ok ? null : r.error.message;
  }
</script>

<section class="rules" data-testid="command-rules">
  <h2 class="display d1">{RULE_WORDS.heading}</h2>
  <p class="muted explain" data-testid="rules-intro">{RULE_WORDS.intro}</p>

  {#if app.commandRules.length === 0}
    <p class="muted" data-testid="rules-empty">{RULE_WORDS.empty}</p>
  {:else}
    <ul class="list" data-testid="rules-list">
      {#each app.commandRules as r (r.id)}
        <li class="rule" data-testid="rule" data-rule={r.id}>
          <span class="text mono sm" data-testid="rule-text"><SafeText value={ruleText(r)} max={600} /></span>
          <button
            type="button"
            class="btn btn-outline"
            data-testid="rule-remove"
            disabled={busy}
            aria-label={tr('Remove the rule {rule}', { rule: ruleText(r) })}
            onclick={() => void remove(r.id)}>{tr('Remove')}</button
          >
        </li>
      {/each}
    </ul>
  {/if}

  <details class="adding" data-testid="rule-adding">
    <summary class="strong">{tr('Add a rule')}</summary>
  <form class="card form" novalidate onsubmit={add} data-testid="rule-form">
    <label>{tr('Program')} <input type="text" bind:value={program} data-testid="rule-program" autocomplete="off" disabled={!ready} /></label>
    <p class="sm muted" data-testid="rule-name-help">{RULE_WORDS.nameHelp()}</p>
    <fieldset class="scope">
      <legend class="strong sm">{tr('Arguments it may have')}</legend>
      <label><input type="radio" name="scope" value="exact" bind:group={scope} data-testid="rule-scope-exact" /> {tr('Exactly these')}</label>
      <label><input type="radio" name="scope" value="prefix" bind:group={scope} data-testid="rule-scope-prefix" /> {tr('These first, then anything')}</label>
      <label><input type="radio" name="scope" value="any" bind:group={scope} data-testid="rule-scope-any" /> {tr('Any arguments')}</label>
    </fieldset>
    {#if scope === 'any'}
      <p class="sm strong" data-testid="rule-any-warning">{RULE_WORDS.anyWarning}</p>
    {:else}
      <label>{`${tr('Arguments, one per line')} `}<textarea rows="3" bind:value={args} data-testid="rule-args"></textarea></label>
    {/if}
    <p class="sm muted" data-testid="rule-code-help">{RULE_WORDS.codeHelp}</p>
    <div class="actions">
      <button type="submit" class="btn btn-ink" data-testid="rule-add" disabled={busy || !ready || program.trim() === ''}>{tr('Add rule')}</button>
    </div>
  </form>
  </details>
  {#if error}<Alert kind="failed" text={say(error)} ondismiss={() => (error = null)} testid="rules-error" />{/if}
</section>

<style>
  .rules {
    display: grid;
    gap: var(--gm-space-4);
    max-width: 760px;
  }

  .explain {
    margin: 0;
  }

  h2 {
    margin: 0;
  }

  summary {
    width: fit-content;
    min-height: var(--gm-hit-min);
    display: flex;
    align-items: center;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-3);
  }

  .rule {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--gm-space-4);
    padding: var(--gm-space-3) var(--gm-space-4);
    background: var(--gm-surface);
    border-radius: var(--gm-radius-sm);
  }

  .text {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .form {
    display: grid;
    gap: var(--gm-space-3);
    padding: var(--gm-space-4);
  }

  .form label {
    display: grid;
    gap: var(--gm-space-2);
  }

  .scope {
    border: 0;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--gm-space-2);
  }

  .scope label {
    display: flex;
    align-items: center;
    gap: var(--gm-space-3);
  }

  .actions {
    display: flex;
    gap: var(--gm-space-4);
  }
</style>

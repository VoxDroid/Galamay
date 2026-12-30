<script lang="ts">
  // What the user lets this chat do (docs/protocol.md section 7, "Access
  // level per chat", "Plan mode" and "Tools per chat"), only when something is
  // held back. Shown only: it is changed in the Galamay app, so nothing in the
  // browser can widen it.
  import type { ChatLimits } from '../../shared/protocol.ts';
  import { limitsWords } from '../lib/text.ts';
  import { tr } from '../../generated/i18n/tr.ts';

  let { limits }: { limits: ChatLimits } = $props();

  const words = $derived(limitsWords(limits));
  const limited = $derived(limits.access !== 'full' || limits.plan || limits.off.length > 0);
</script>

{#if limited}
  <section class="limits sm" data-testid="chat-limits" data-access={limits.access} data-plan={limits.plan} aria-label={tr('What this chat may do')}>
    <p><span class="strong">{tr('This chat:')}</span> <span class="strong" data-testid="chat-limits-name">{words.name}</span></p>
    <p class="muted">{words.line}</p>
    {#if words.off !== null}<p class="muted" data-testid="chat-limits-off">{words.off}</p>{/if}
  </section>
{/if}

<style>
  .limits {
    display: grid;
    gap: var(--gm-space-2);
    min-width: 0;
  }
</style>

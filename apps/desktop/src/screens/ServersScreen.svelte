<script lang="ts">
  // Tools: one card for each connection to another program or service, added
  // or not (protocol section 6, "Connected servers"), a box to paste any
  // other into, and the ways to the AI's other tools. Every change is saved
  // as a whole set, which the engine checks first.
  import type { AppState } from '../lib/state.svelte.ts';
  import type { ServerConfig } from '../lib/types.ts';
  import { refocus } from '../lib/focus.ts';
  import { isReady, READY_SERVERS, type About, type ReadyServer } from '../lib/ready-servers.ts';
  import { lastPart } from '../lib/paste.ts';
  import { onWindows } from '../lib/text.ts';
  import Alert from '../lib/components/Alert.svelte';
  import Glyph from '../lib/components/Glyph.svelte';
  import ToolCard from './ToolCard.svelte';
  import PasteBox from './PasteBox.svelte';
  import ExtraToolsSettings from './ExtraToolsSettings.svelte';
  import { onMount, tick, untrack } from 'svelte';
  import { say, tr } from '../generated/i18n/tr.ts';

  let { app }: { app: AppState } = $props();

  interface Card {
    key: string;
    title: string;
    about: About;
    ready: ReadyServer | null;
    server: ServerConfig | null;
  }

  /** What a server of the user's own is, in a few words. */
  function about(s: ServerConfig): About {
    const t = s.transport;
    if (t.kind === 'stdio') return { kind: 'program', name: lastPart(t.program) };
    // The host alone: what stands before an @ in an address is not where it goes.
    return { kind: 'address', host: URL.canParse(t.url) ? new URL(t.url).host : t.url };
  }

  let note = $state<string | null>(null);
  /** Both the saved servers and the programs on this computer were looked at. */
  let looked = $state(false);
  onMount(() => {
    void Promise.all([app.loadServers(), app.detectPrograms()]).then(() => {
      looked = true;
      // Opening the page is a wish for them to work: what failed is tried once.
      app.servers?.filter((s) => s.state === 'failed').forEach((s) => void app.reconnectServer(s.name));
    });
  });

  /** Every saved server; none until they are read. */
  const saved = $derived(app.mcpConfig?.servers ?? []);
  const cards = $derived.by((): Card[] => {
    const rest = [...saved];
    const made: Card[] = READY_SERVERS.filter((r) => onWindows() || !r.windowsOnly).map((ready) => {
      // The one saved under its own name, when two run the same thing.
      const server = rest.find((s) => s.name === ready.name && isReady(ready, s)) ?? rest.find((s) => isReady(ready, s)) ?? null;
      if (server) rest.splice(rest.indexOf(server), 1);
      return { key: ready.name, title: ready.title, about: { kind: 'said', text: ready.detail }, ready, server };
    });
    return [...made, ...rest.map((server): Card => ({ key: `own:${server.name}`, title: server.name, about: about(server), ready: null, server }))];
  });

  /**
   * The order on the page: what is added comes first, then the programs found
   * here. It is settled
   * when the page is read and holds while it is open, so a card does not move
   * from under the hand that switches it.
   */
  let order = $state<string[]>([]);
  $effect.pre(() => {
    if (!looked) return;
    const now = cards;
    untrack(() => {
      const kept = order.filter((k) => now.some((c) => c.key === k));
      const rank = (c: Card): number => (c.server !== null ? 0 : app.programsFound[c.key] ? 1 : 2);
      const fresh = now.filter((c) => !kept.includes(c.key)).sort((a, b) => rank(a) - rank(b));
      order = [...kept, ...fresh.map((c) => c.key)];
    });
  });
  const listed = $derived(order.map((k) => cards.find((c) => c.key === k)).filter((c) => c !== undefined));

  const told = (message: string): void => {
    note = message;
  };

  const statusOf = (name: string | undefined) => app.servers?.find((s) => s.name === name);

  /** The page of skills, at the part named, with the keyboard on its heading. */
  async function toSkills(part: string | null): Promise<void> {
    app.screen = 'skills';
    await tick();
    const heading = document.getElementById(part ?? 'skills-title');
    heading?.setAttribute('tabindex', '-1');
    heading?.focus({ preventScroll: true });
    if (part) heading?.scrollIntoView({ block: 'start' });
  }
</script>

<section aria-labelledby="tools-title" class="screen">
  <h1 id="tools-title" class="display d2" tabindex="-1">{tr('Tools')}</h1>
  <p class="lg explain">
    {tr('Let the AI use other programs and services. Galamay does not control what their tools do: it cannot limit them to your folders or undo them.')}
  </p>

  {#if app.serversError}<Alert kind="failed" text={say(app.serversError)} testid="servers-load-error" />{/if}
  <div aria-live="polite">
    {#if note}
      <Alert
        kind="done"
        text={say(note)}
        ondismiss={() => {
          note = null;
          refocus(() => document.getElementById('tools-title'));
        }}
        testid="servers-note"
      />
    {/if}
  </div>

  <ul class="grid" data-testid="tool-cards" aria-busy={!looked}>
    {#each listed as c (c.key)}
      <ToolCard {app} title={c.title} about={c.about} ready={c.ready} server={c.server} servers={saved} status={statusOf(c.server?.name)} found={app.programsFound[c.key] === true} onnote={told} />
    {/each}
  </ul>

  {#if app.mcpConfig}<PasteBox {app} servers={saved} onnote={told} />{/if}

  <ul class="rows">
    <li>
      <button type="button" class="row" data-testid="tools-skills" onclick={() => void toSkills(null)}>
        <span class="strong">{tr('Skills and prompts')}</span>
        <span class="sm muted">{tr('What the AI can read how to do, and words you send often')}</span>
      </button>
    </li>
    <li>
      <button type="button" class="row" data-testid="tools-roles" onclick={() => void toSkills('roles-title')}>
        <span class="strong">{tr('Roles, commands and hooks')}</span>
        <span class="sm muted">{tr('Ready ways of working, your own /commands, and programs run around the AI\'s calls')}</span>
      </button>
    </li>
    <li>
      <details data-testid="tools-extra">
        <summary class="row">
          <span class="strong">{tr('Extra tools')} <span class="chev"><Glyph name="expand" size={16} /></span></span>
          <span class="sm muted">{tr('System information, databases, the clipboard and screenshots')}</span>
        </summary>
        <div class="extra"><ExtraToolsSettings {app} /></div>
      </details>
    </li>
  </ul>
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
  }

  .explain {
    max-width: 760px;
  }

  #tools-title:focus {
    outline: none;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(260px, 100%), 1fr));
    gap: var(--gm-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .rows li {
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .row {
    display: grid;
    gap: var(--gm-space-1);
    width: 100%;
    padding: var(--gm-space-3) var(--gm-space-2);
    border: 0;
    background: none;
    color: var(--gm-text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .row:hover {
    background: var(--gm-sunk);
  }

  .row:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: -2px;
  }

  summary.row {
    list-style: none;
  }

  summary.row::-webkit-details-marker {
    display: none;
  }

  /* The row opens in place: the arrow points down when it is open. */
  .chev {
    display: inline-flex;
    vertical-align: middle;
    transform: rotate(-90deg);
    transition: transform var(--gm-dur-reach) var(--gm-ease-reach);
  }

  details[open] .chev {
    transform: none;
  }

  .extra {
    padding: 0 var(--gm-space-2) var(--gm-space-3);
  }

  /* The row above already names them. */
  .extra :global(legend) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>

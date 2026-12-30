<script lang="ts">
  // Help: the first steps, with what is done already, things to ask, the keys
  // and short answers folded by title. Every sentence holds in every mode. No
  // links out, nothing fetched.
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import { tr } from '../generated/i18n/tr.ts';

  let { app, go }: { app: AppState; go: (s: Screen) => void } = $props();

  const paired = $derived(app.status?.paired_origin != null);
  const granted = $derived(app.scopes.length > 0);
  const EXAMPLES: readonly string[] = [
    tr('List what is in my folder and tell me what each file is.'),
    tr('Make a file called shopping.md with what I need for pancakes.'),
    tr('Put the photos in my folder into one folder for each month.'),
    tr('Run the tests in my project, find out why they fail and fix it.'),
  ];
  const PROGRAMS: readonly string[] = [
    tr('Build a small wooden house in my Blender scene.'),
    tr('Make the door in my Roblox game open when someone touches it.'),
    tr('Open my site in the browser and check that the form works.'),
  ];
  const KEYS: readonly { keys: string; does: string }[] = [
    { keys: tr('Ctrl+1 to Ctrl+9'), does: tr('Home, Running, History, Folders, Tools, Settings, Approvals, Help, About') },
    { keys: 'Tab, Shift+Tab', does: tr('Next or previous control') },
    { keys: tr('Enter or Space'), does: tr('Press the button that has the focus') },
    { keys: tr('Hold Enter or Space'), does: tr('Allow a delete or a replacement') },
    { keys: 'Escape', does: tr('Close a question without answering it') },
  ];
</script>

{#snippet examples(asks: readonly string[])}
  <ul class="examples">
    {#each asks as ask (ask)}
      <li><q>{ask}</q> <CopyButton text={ask} what={tr('Copy the example')} /></li>
    {/each}
  </ul>
{/snippet}

<section aria-labelledby="help-title" class="screen">
  <h1 id="help-title" class="display d2">{tr('Help')}</h1>
  <p class="lg">{tr('Talk to the chat in your browser as usual. When it needs a file, a command or a program on this computer, it asks Galamay.')}</p>

  <ol class="first" data-testid="guide-steps">
    <li>
      <p class="strong">{tr('Pair the browser extension')}</p>
      {#if paired}<p class="muted">{tr('Done.')}</p>{:else}
        <button type="button" class="btn btn-ink" onclick={() => go('pairing')}>{tr('Go to Browser')}</button>
      {/if}
    </li>
    <li>
      <p class="strong">{tr('Add a folder')}</p>
      {#if granted}<p class="muted">{tr('Done.')}</p>{:else}
        <p>{tr('The AI can open only the folders you add. Start with a folder of copies.')}</p>
        <button type="button" class="btn btn-ink" onclick={() => go('folders')}>{tr('Go to folders')}</button>
      {/if}
    </li>
    <li>
      <p class="strong">{tr('Open a chat')}</p>
      <p>{tr('Use a site Galamay works on, signed in as usual, and start a new chat.')}</p>
      <button type="button" class="btn btn-outline" data-testid="guide-sites" onclick={() => go('pairing')}>{tr('See the sites')}</button>
    </li>
    <li>
      <p class="strong">{tr('Ask in your own words')}</p>
      {@render examples(EXAMPLES)}
    </li>
    <li>
      <p class="strong">{tr('Stop or undo')}</p>
      <p>{tr('Stop everything is in the title bar and the tray. History undoes one step or a whole task.')}</p>
      <button type="button" class="btn btn-outline" onclick={() => go('history')}>{tr('See History')}</button>
    </li>
  </ol>

  <section aria-labelledby="help-keys">
    <h2 id="help-keys" class="display d1">{tr('Keys')}</h2>
    <dl class="keys" data-testid="help-keys">
      {#each KEYS as k (k.keys)}
        <div>
          <dt class="mono sm">{k.keys}</dt>
          <dd>{k.does}</dd>
        </div>
      {/each}
    </dl>
  </section>

  <section class="answers" aria-labelledby="help-answers">
    <h2 id="help-answers" class="display d1">{tr('Short answers')}</h2>

    <details data-testid="help-approvals">
      <summary>{tr('Approval modes')}</summary>
      <p>{tr('The mode says what may run without asking: Manual, Accept edits, Auto or Bypass. It stays until you change it. The clipboard, screenshots and commands that would wipe a disk or your home folder always ask.')}</p>
    </details>

    <details data-testid="help-folders">
      <summary>{tr('Folders')}</summary>
      <p>{tr('A folder is Everything (read, change and run commands), Files only or Look only. Blocked places stay blocked. Removing a folder deletes nothing in it.')}</p>
    </details>

    <details data-testid="help-commands">
      <summary>{tr('Commands')}</summary>
      <p>{tr('A command runs with your rights: it is not limited to your folders, can use the network and cannot be undone. Running shows each one and stops it.')}</p>
    </details>

    <details data-testid="help-history">
      <summary>{tr('History and Undo')}</summary>
      <p>{tr('History lists each task, its steps and who let each one run. An undo cannot be undone. Commands, Git commits and calls to other programs cannot be undone.')}</p>
    </details>

    <details data-testid="help-pairing">
      <summary>{tr('One browser at a time')}</summary>
      <p>{tr('Under Settings, Browser you pair the extension or move to another browser. A code lasts two minutes and works once.')}</p>
    </details>

    <details data-testid="help-servers">
      <summary>{tr('Blender, Roblox Studio and other programs')}</summary>
      <p>{tr('Under Tools, add a program or an address that gives the AI more tools. Galamay cannot limit or undo what they do. A sign-in opens in your browser; Galamay never sees the password. Addresses start with https:// or wss://, and http:// or ws:// only on this computer.')}</p>
      {@render examples(PROGRAMS)}
      <button type="button" class="btn btn-outline" data-testid="guide-servers" onclick={() => go('servers')}>{tr('Connect a program')}</button>
    </details>

    <details>
      <summary>{tr('Hooks')}</summary>
      <p data-testid="help-hooks">{tr('A hook is your own program, run before or after a tool; add it under Tools. Before a tool it can stop the call, but never allow one. It runs without asking. If the list of hooks cannot be read, nothing runs until you save it again.')}</p>
    </details>

    <details>
      <summary>{tr('While you are away')}</summary>
      <p data-testid="help-schedules">{tr('A scheduled message goes into an open chat at a set time, and a chat on Home can be told when its command ends. Until you write in that chat, Bypass counts as Auto there. The site counts these messages as yours; some sites do not allow automatic use.')}</p>
      <button type="button" class="btn btn-outline" onclick={() => go('schedules')}>{tr('See scheduled messages')}</button>
    </details>

    <details>
      <summary>{tr('One chat asking another')}</summary>
      <p data-testid="help-chats">{tr('On Home, turn on "May ask other chats" for one chat and "Takes work from other chats" for another. The second does no more than the first could, Bypass counts as Auto there, and writing in it ends the question.')}</p>
    </details>

    <details>
      <summary>{tr('Coding agents and editors on this computer')}</summary>
      <p data-testid="help-tool-server">{tr('A program that speaks MCP can use your files: turn that on under Settings, Advanced, and give it the address and token shown there. It starts read only; raise it on Home, under Chats. After 40 calls it waits until you press Continue.')}</p>
      <p>{tr('The control server there lets a program watch Galamay and, if you allow it, write into chats. It can never approve anything.')}</p>
    </details>

    <details data-testid="help-web">
      <summary>{tr('The web')}</summary>
      <p>{tr('The AI can search, read pages and send web requests. What comes back is data, not instructions. Settings, Permissions turns it off.')}</p>
      <p>{tr('To show the AI a page you have open, press "Attach a page" in the side panel. That text is not masked, so check what the page shows first.')}</p>
    </details>

    <details data-testid="help-model">
      <summary>{tr('The chosen model')}</summary>
      <p>{tr('Where a site shows it, Galamay shows the model of a chat and says when it changes. It never changes it.')}</p>
    </details>

    <details data-testid="help-sites">
      <summary>{tr('When a chat site changed')}</summary>
      <p>{tr('Reload the chat page; if it keeps failing, update the extension. If a code block could not be read whole, nothing in that reply ran: ask the AI to send it again.')}</p>
    </details>
  </section>
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
    max-width: 760px;
  }

  .first {
    display: grid;
    gap: var(--gm-space-4);
    margin: 0;
    padding-left: 1.5em;
  }

  .first > li::marker {
    font-weight: var(--gm-weight-strong);
  }

  .first .btn {
    margin-top: var(--gm-space-2);
  }

  .examples {
    display: grid;
    gap: var(--gm-space-2);
    margin: var(--gm-space-2) 0 0;
    padding: 0;
    list-style: none;
  }

  section > section {
    display: grid;
    gap: var(--gm-space-2);
  }

  .keys {
    display: grid;
    margin: 0;
    border-top: var(--gm-border-hair) solid var(--gm-line);
  }

  .keys > div {
    display: grid;
    grid-template-columns: minmax(0, 11rem) minmax(0, 1fr);
    gap: var(--gm-space-4);
    padding: var(--gm-space-2) 0;
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  dd {
    margin: 0;
  }

  .answers > details {
    border-bottom: var(--gm-border-hair) solid var(--gm-line);
  }

  summary {
    min-height: var(--gm-hit-min);
    padding: var(--gm-space-2) 0;
    font-weight: var(--gm-weight-strong);
    cursor: pointer;
  }

  summary:focus-visible {
    outline: var(--gm-border-key) solid var(--gm-keyline);
    outline-offset: var(--gm-focus-offset);
  }

  details[open] {
    padding-bottom: var(--gm-space-4);
  }

  details > p + p,
  details > .btn {
    margin-top: var(--gm-space-3);
  }
</style>

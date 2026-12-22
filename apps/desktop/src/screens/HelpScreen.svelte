<script lang="ts">
  // How to use Galamay: the first steps, with what is done already, things to
  // ask, and short answers. No links out, nothing fetched.
  import type { AppState, Screen } from '../lib/state.svelte.ts';
  import CopyButton from '../lib/components/CopyButton.svelte';
  import { tr } from '../generated/i18n/tr.ts';

  let { app, go }: { app: AppState; go: (s: Screen) => void } = $props();

  const paired = $derived(app.status?.paired_origin != null);
  const granted = $derived(app.scopes.length > 0);
  const EXAMPLES: readonly { ask: string; what: string }[] = [
    { ask: tr('List what is in my folder and tell me what each file is.'), what: tr('It only looks. A good first try.') },
    { ask: tr('Make a file called shopping.md with what I need for pancakes.'), what: tr('It makes one new file, after you allow it.') },
    { ask: tr('Put the photos in my folder into one folder for each month.'), what: tr('It moves files. You can undo all of it at once.') },
    { ask: tr('Find every file that mentions "invoice" and write a short list of them in invoices.md.'), what: tr('It reads many files and writes one.') },
    { ask: tr('Run the tests in my project, find out why they fail and fix it.'), what: tr('It runs commands and edits the code. Turn commands on for the folder first.') },
  ];
  const PROGRAMS: readonly { ask: string; what: string }[] = [
    { ask: tr('Build a small wooden house in my Blender scene.'), what: tr('It works in the Blender you have open.') },
    { ask: tr('Make the door in my Roblox game open when someone touches it.'), what: tr('It writes the script in Roblox Studio.') },
    { ask: tr('Open my site in the browser and check that the form works.'), what: tr('It uses a web browser of its own.') },
  ];
</script>

<section aria-labelledby="help-title" class="screen">
  <h1 id="help-title" class="display d2">{tr('How to use Galamay')}</h1>
  <p class="lg">
    {tr('Galamay turns web AI chats like ChatGPT and Gemini into agents on this computer. You talk to the chat in your browser, as always. When it needs a file, a command or another program here, it asks Galamay, and Galamay asks you.')}
  </p>

  <ol class="first" data-testid="guide-steps">
    <li>
      <p class="strong">{tr('Pair the browser extension')}</p>
      {#if paired}<p class="muted">{tr('Done.')}</p>{:else}
        <p>{tr('It connects your browser to this app. You do this once.')}</p>
        <button type="button" class="btn btn-ink" onclick={() => go('pairing')}>{tr('Go to pairing')}</button>
      {/if}
    </li>
    <li>
      <p class="strong">{tr('Grant a folder')}</p>
      {#if granted}<p class="muted">{tr('Done. The AI can open files only in the folders you granted.')}</p>{:else}
        <p>{tr('The AI can open files only in the folders you grant. Start with a folder of copies.')}</p>
        <button type="button" class="btn btn-ink" onclick={() => go('folders')}>{tr('Go to folders')}</button>
      {/if}
    </li>
    <li>
      <p class="strong">{tr('Open a chat')}</p>
      <p>{tr('Use one of the sites Galamay works on, signed in as usual, and start a new chat.')}</p>
      <button type="button" class="btn btn-outline" data-testid="guide-sites" onclick={() => go('sites')}>{tr('See the sites')}</button>
    </li>
    <li>
      <p class="strong">{tr('Ask in your own words')}</p>
      <p>
        {tr('Galamay puts its instructions in front of your first message by itself, so the AI knows your folders and tools. Try one of these:')}
      </p>
      <ul class="examples">
        {#each EXAMPLES as e (e.ask)}
          <li><q>{e.ask}</q> <CopyButton text={e.ask} what={tr('Copy the example')} /><br /><span class="sm muted">{e.what}</span></li>
        {/each}
      </ul>
    </li>
    <li>
      <p class="strong">{tr('Answer its questions')}</p>
      <p>
        {tr('When it wants to change something, the arm brings you the question. Read what will change under Approvals, then allow or deny it. The result goes back to the chat and the AI goes on.')}
      </p>
    </li>
    <li>
      <p class="strong">{tr('Change your mind')}</p>
      <p>{tr('History lists each task. Undo one step or all of it. To stop the AI while it works, choose "Stop this task" on Home.')}</p>
      <button type="button" class="btn btn-outline" onclick={() => go('history')}>{tr('See History')}</button>
    </li>
  </ol>

  <section aria-labelledby="help-more">
    <h2 id="help-more" class="display d1">{tr('Use it with other programs')}</h2>
    <p>
      {tr('The AI can also work in Blender, Roblox Studio, a web browser and any other program that offers its tools through MCP. Each has its steps under Settings, Tool servers. Keep the other program open while the AI uses it, and ask in the same words as always:')}
    </p>
    <ul class="examples">
      {#each PROGRAMS as e (e.ask)}
        <li><q>{e.ask}</q> <CopyButton text={e.ask} what={tr('Copy the example')} /><br /><span class="sm muted">{e.what}</span></li>
      {/each}
    </ul>
    <div><button type="button" class="btn btn-outline" data-testid="guide-servers" onclick={() => go('servers')}>{tr('Connect a program')}</button></div>
  </section>

  <section aria-labelledby="help-agents">
    <h2 id="help-agents" class="display d1">{tr('Let one AI pass work to another')}</h2>
    <p>
      {tr('A coding agent on this computer can send a job to a chat in your browser and read the answer. For example, it asks Gemini Task, which works on a computer in the cloud, to look for bugs in your public repository. Switch it on under Settings, For developers: turn on the control server, then allow sending messages. The agent can never approve a change for you.')}
    </p>
  </section>

  <h2 class="display d2">{tr('Short answers')}</h2>

  <section aria-labelledby="help-pairing">
    <h2 id="help-pairing" class="display d1">{tr('Pairing')}</h2>
    <p>
      {tr('Galamay works with its browser extension. Open the extension\'s side panel, choose "Pair with the app", then choose Pair under Settings, Pairing here and type the six digits on the extension\'s page. A code lasts two minutes and works once. Unpair here to cut the link at any time.')}
    </p>
  </section>

  <section aria-labelledby="help-folders">
    <h2 id="help-folders" class="display d1">{tr('Folders and access')}</h2>
    <p>
      {tr('An AI chat can only reach files inside the folders you grant on the Folders screen. Read only lets it look; read and write lets it ask to create, change, move and delete files. Removing a folder from the list deletes nothing in it.')}
    </p>
  </section>

  <section aria-labelledby="help-approvals">
    <h2 id="help-approvals" class="display d1">{tr('Approvals and modes')}</h2>
    <p>
      {tr('When the AI asks to change something, the request waits on the Approvals screen and in the extension until you answer. Nothing changes before that. The approval mode in Settings decides what may go ahead without asking; Manual asks every time, and Bypass lasts only until Galamay quits.')}
    </p>
  </section>

  <section aria-labelledby="help-commands">
    <h2 id="help-commands" class="display d1">{tr('Commands and processes')}</h2>
    <p>
      {tr('Commands are off until you turn them on for a read and write folder on the Folders screen. A command runs a program with your rights: it is not limited to your granted folders, can use the network, and Galamay cannot undo what it does. Each command asks first, except in Bypass or where one of your rules allows it. Settings, Processes shows what runs, with its output, and stops any of them.')}
    </p>
    <p data-testid="help-hooks">
      {tr('A hook is a program of your own that Galamay runs before or after a tool, under Settings, Skills. One before a tool can stop the call, one after it can add a note; neither can allow anything. Hooks run without asking, in Bypass too, and History shows each run. While a hook runs before a call, the calls of other chats wait. A hook limited to a folder is for the calls that name a place in it; a command can reach files its call does not name. If the list of hooks cannot be read, nothing is run until you save it again there.')}
    </p>
  </section>

  <section aria-labelledby="help-away">
    <h2 id="help-away" class="display d1">{tr('While you are away')}</h2>
    <p data-testid="help-schedules">
      {tr('Under Settings, Scheduled messages, Galamay can send a message into an open chat at a set time: once, on chosen days, or every few hours. On Home, each chat also has a switch that tells the AI when a command it left running has ended. Both are yours to set, only here; both need Galamay running and the chat open and free, send nothing in Bypass, and keep to a daily limit. Some sites work slowly in a background tab, so a chat left in front is surer. After such a message, until you write in that chat, Galamay is as careful there as after the AI has read a file: Auto then asks before it deletes, moves a folder or changes what runs by itself. The chat site counts these messages like your own, and some sites do not allow automatic use.')}
    </p>
    <button type="button" class="btn btn-outline" onclick={() => go('schedules')}>{tr('See scheduled messages')}</button>
  </section>

  <section aria-labelledby="help-chats">
    <h2 id="help-chats" class="display d1">{tr('Work for a second chat')}</h2>
    <p data-testid="help-chats">
      {tr('The AI in one chat can ask the AI in another open chat to do a piece of work, and gets the answer back. It is off until you turn on "May ask other chats" for the first chat and "Takes work from other chats" for the second, on Home. You approve the text before it goes, in every mode but Bypass, and the second chat\'s site counts it like a message of yours. Until you write in the second chat, it may do no more than the first could, Bypass counts as Auto there, and it cannot ask other chats. The answer is that chat\'s next full reply, and nothing else of it. Writing in the second chat ends the question.')}
    </p>
  </section>

  <section aria-labelledby="help-servers">
    <h2 id="help-servers" class="display d1">{tr('Tool servers')}</h2>
    <p>
      {tr('A tool server is a program on this computer, or an address, that gives the AI more tools. Add one under Settings, Tool servers; some are ready-made, and a program is started with your rights. Galamay cannot limit those tools to your folders or undo what they do, so each call asks first unless you chose "Allow without asking" for that tool. You can switch off any tool, or the whole server. An address can start with https:// or wss://; wss:// is a WebSocket. A plain http:// or ws:// address works for a server on this computer only.')}
    </p>
    <p>
      {tr('When a server at an address asks for a sign-in, press "Sign in" on it. Galamay names the host, then opens your browser; your password goes there, not to Galamay. The AI cannot start a sign-in and never sees the tokens. "Sign out" deletes them.')}
    </p>
  </section>

  <section aria-labelledby="help-tool-server">
    <h2 id="help-tool-server" class="display d1">{tr("Other programs using Galamay's tools")}</h2>
    <p data-testid="help-tool-server">
      {tr("An editor, a desktop chat app or an agent in a terminal that speaks MCP can work on your files with Galamay's tools. Turn on the tool server under Settings, For developers, and give the program the address and the token shown there. It starts read only; raise it under Chat access while it is connected. It asks for approval as a chat does (in Bypass it is treated as Auto), and History and Undo cover what it did. It is not the control server, which lets a program look at Galamay itself. New token there cuts off every program that had the old one. After 40 calls a program's work is paused until you press Continue for it, and connecting again does not start the count anew.")}
    </p>
  </section>

  <section aria-labelledby="help-web">
    <h2 id="help-web" class="display d1">{tr('The web')}</h2>
    <p>
      {tr('The AI can search the web, read a page and send a web request. Each asks first and shows the search words or the address, except to hosts you listed for Auto mode and in Bypass mode. What comes back is data from the internet, not an instruction. Settings, Privacy and web switches all of it off.')}
    </p>
    <p>
      {tr("A search goes to DuckDuckGo's results page, which needs no key. Galamay reads that public page, so it can change or refuse a search; the AI is then told the search was not done, and no results are made up. In the same settings you can name your own SearXNG instance instead. Either way the search words go to that service. One on this computer or your network needs local addresses allowed, and then each search asks.")}
    </p>
    <p>
      {tr('To show the AI a page you have open, press "Attach a page" in the extension\'s side panel. You choose the tabs, their text, as far as Galamay can tell it is visible, goes into the message box as a file, and you send it. Only you can start this. The text is not masked, so check what a page shows first.')}
    </p>
  </section>

  <section aria-labelledby="help-history">
    <h2 id="help-history" class="display d1">{tr('History and Undo')}</h2>
    <p>
      {tr('History lists every task with its steps and who allowed each one. Undo puts files back as they were before a step or a whole task; it asks first, and an undo cannot itself be undone. Commands, Git commits and worktrees, and calls to other programs cannot be undone.')}
    </p>
  </section>

  <section aria-labelledby="help-model">
    <h2 id="help-model" class="display d1">{tr('The chosen model')}</h2>
    <p>
      {tr('Where the site shows it (not ChatGPT, DeepSeek, OpenRouter or Perplexity), Status, History and the extension show which model a chat uses, and say when it changes while a task runs. Settings, Safety can pause the task then. Galamay never changes the model.')}
    </p>
  </section>

  <section aria-labelledby="help-sites">
    <h2 id="help-sites" class="display d1">{tr('When a chat site changed')}</h2>
    <p>
      {tr("Chat sites change their pages from time to time, and the extension may then stop seeing replies or sending results. Nothing is changed on your computer when that happens. Reload the chat page; if it keeps failing, update the extension, and say what you saw on the project's page (see About).")}
    </p>
    <p>
      {tr('If the side panel says a code block could not be read whole, nothing in that reply was run: ask the AI to send it again.')}
    </p>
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
    gap: var(--gm-space-5);
    margin: 0;
    padding-left: 1.5em;
  }

  .first > li::marker {
    font-weight: var(--gm-weight-strong);
  }

  .first .btn {
    margin-top: var(--gm-space-3);
  }

  .examples {
    display: grid;
    gap: var(--gm-space-3);
    margin: var(--gm-space-3) 0 0;
    padding: 0;
    list-style: none;
  }

  section > section {
    display: grid;
    gap: var(--gm-space-2);
  }
</style>

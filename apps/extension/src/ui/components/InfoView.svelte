<script lang="ts">
  // About and Help, shown in place of the page's own content in the side
  // panel and on the pairing page. About names the extension, its version
  // (from the manifest), who develops it, its licence and where its privacy
  // text is. Help says in short plain sections how Galamay is used. Nothing
  // here makes a network request; links open only when the user follows one.
  import { FROM_APP } from '../../shared/internal.ts';
  import { APPROVAL_MODES } from '../../shared/protocol.ts';
  import { EVERY_MODE_WORDS, MODE_WORDS } from '../../shared/approval-modes.ts';
  import { tr, trKey } from '../../generated/i18n/tr.ts';
  import Tr from '../../generated/i18n/Tr.svelte';

  let { view, onback }: { view: 'about' | 'help'; onback: () => void } = $props();

  /** The view replaced what had the focus: it goes to the way back. */
  function focus(el: HTMLButtonElement): void {
    el.focus();
  }

  const REPO = 'https://github.com/VoxDroid/Galamay';
  const manifest = ((): chrome.runtime.Manifest | null => {
    try {
      return chrome.runtime.getManifest();
    } catch {
      return null;
    }
  })();
  const version = manifest?.version ?? tr('unknown');
  /** Loaded from the folder the app keeps up to date (src/background/app-copy.ts). */
  const fromApp = manifest?.version_name?.endsWith(FROM_APP) === true;

  const CHIPS: ReadonlyArray<[string, string]> = [
    [tr('idle'), tr('Only the Galamay mark: Galamay is on in this chat and nothing is going on.')],
    [tr('done'), tr('The last task ended. It says so until you write again.')],
    [tr('failed'), tr('The last task failed; the side panel says why.')],
    [tr('working'), tr('The AI is answering, or Galamay is typing results.')],
    [tr('needs approval'), tr('A change waits for your answer in the side panel or the Galamay app.')],
    [tr('needs you'), tr('The chat site waits for you: a bot check, a question, a message limit or a sign-in. The chip says which.')],
    [tr('file waiting'), tr('A file you attached may be in the message box: Galamay sends nothing until you send your message.')],
    [tr('paused'), tr('The task is paused; the side panel says why.')],
    [tr('not sent'), tr('Galamay could not put a message in the chat; the side panel says why.')],
    [tr('not connected'), tr('The Galamay app is not running or not paired, so the AI cannot use it: start the app before you send.')],
    [tr('not in use'), tr('Galamay works only in chats you choose, and this one is not chosen.')],
  ];
</script>

<section class="info" data-testid={`info-${view}`} aria-labelledby="info-title">
  <p><button type="button" class="text-btn sm" data-testid="info-back" use:focus onclick={onback}>{tr('Back')}</button></p>

  {#if view === 'about'}
    <h2 id="info-title" class="display d3">{tr('About Galamay')}</h2>
    <p data-testid="about-pitch">{tr('Turns web AI chats like ChatGPT and Gemini into agents on your computer.')}</p>
    <dl class="facts sm">
      <div>
        <dt class="muted">{tr('Version')}</dt>
        <dd data-testid="about-version">{version}</dd>
      </div>
      <div>
        <dt class="muted">{tr('Developed by')}</dt>
        <!-- i18n: same -->
        <dd>VoxDroid, <a href={REPO} target="_blank" rel="noopener noreferrer" data-testid="about-repo">github.com/VoxDroid/Galamay</a></dd>
      </div>
      <div>
        <dt class="muted">{tr('Licence')}</dt>
        <dd>{tr('MIT or Apache-2.0, at your choice')}</dd>
      </div>
      <div>
        <dt class="muted">{tr('Privacy')}</dt>
        <dd><a href={`${REPO}/blob/main/PRIVACY.md`} target="_blank" rel="noopener noreferrer" data-testid="about-privacy">{tr('What Galamay keeps and sends')}</a></dd>
      </div>
    </dl>
    <p class="sm muted" data-testid="about-updates">
      {#if fromApp}{tr('The extension checks for nothing online. It stays up to date with the Galamay app.')}{:else}
      <Tr text="The extension checks for nothing online and does not update by itself. New versions are under <a>Releases</a>: unpack the new one over the old folder and press Reload on the browser's extensions page.">
        {#snippet a(words)}<a href={`${REPO}/releases/latest`} target="_blank" rel="noopener noreferrer" data-testid="about-releases">{words}</a>{/snippet}
      </Tr>
      {/if}
    </p>
  {:else}
    <h2 id="info-title" class="display d3">{tr('Help')}</h2>

    <h3 class="strong">{tr('What you can ask for')}</h3>
    <p class="sm">
      {tr('Write in the chat as always. The AI can work with files in the folders you granted, run commands where you allow them, and use programs such as Blender and Roblox Studio that you connected in the app. Some things to ask:')}
    </p>
    <ul class="sm">
      <li>{tr('"Sort the photos in my folder by month."')}</li>
      <li>{tr('"Run the tests, find out why they fail and fix it."')}</li>
      <li>{tr('"Build a small wooden house in my Blender scene."')}</li>
    </ul>

    <h3 class="strong">{tr('Pairing')}</h3>
    <p class="sm">
      {tr('The extension works together with the Galamay app on this computer. Open Pairing, then type the six-digit code the app shows. Pair again after you reinstall either one.')}
    </p>

    <h3 class="strong">{tr('Where Galamay works')}</h3>
    <ul class="sm">
      <li>
        <Tr text="<b>Every chat:</b> Galamay works in every chat of the supported sites. This is how it starts.">
          {#snippet b(words)}<span class="strong">{words}</span>{/snippet}
        </Tr>
      </li>
      <li>
        <!-- eslint-disable-next-line svelte/no-useless-mustaches -- the sentence has quotes in it -->
        <Tr text={'<b>Only when I ask:</b> Galamay works only in a chat you choose with "Use Galamay in this chat".'}>
          {#snippet b(words)}<span class="strong">{words}</span>{/snippet}
        </Tr>
      </li>
      <li>
        <Tr text="<b>Off:</b> Galamay leaves every chat page alone. The link to the app stays.">
          {#snippet b(words)}<span class="strong">{words}</span>{/snippet}
        </Tr>
      </li>
    </ul>
    <p class="sm">{tr('Each site can also be switched off on its own.')}</p>

    <h3 class="strong">{tr('Attach a page')}</h3>
    <p class="sm">
      {tr('"Attach a page" lists the web pages open in this window. Choose up to five and their text, as far as Galamay can tell it is visible, goes into the message box as a file; you send it yourself. Until then Galamay sends nothing of its own on that page, in whatever chat it shows. If you remove the file, press "The file is gone". The browser asks first, for your tabs and then for the chosen sites only, and Galamay gives that back right after. The text is not masked, so check what a page shows. Pictures are not taken.')}
    </p>

    <h3 class="strong">{tr('The chip on the chat page')}</h3>
    <p class="sm">{tr("Click it to open the side panel (in Firefox, click the Galamay icon). While a task goes on, its Stop button stops it. With a to-do list it shows how far the AI is.")}</p>
    <ul class="sm">
      {#each CHIPS as [word, means], i (i)}
        <li><span class="strong">{`${word}:`}</span>{` ${means}`}</li>
      {/each}
    </ul>

    <h3 class="strong">{tr('Approval modes')}</h3>
    <ul class="sm">
      {#each APPROVAL_MODES as mode (mode)}
        <li><span class="strong">{`${trKey(MODE_WORDS[mode].name)}:`}</span>{` ${trKey(MODE_WORDS[mode].line)}`}</li>
      {/each}
    </ul>
    <p class="sm">{trKey(EVERY_MODE_WORDS)}</p>
    <p class="sm">{tr('The mode is chosen in the Galamay app. The side panel can only lower it.')}</p>

    <h3 class="strong">{tr('When a chat site changed')}</h3>
    <p class="sm">
      <Tr text="Chat sites change their pages. When Galamay says it cannot read a chat page, or that a version of the page is not supported yet, it does nothing there until it is updated. Your chat goes on as usual. Please report it, with the site's name, at <a>github.com/VoxDroid/Galamay/issues</a>.">
        {#snippet a(words)}<a href={`${REPO}/issues`} target="_blank" rel="noopener noreferrer" data-testid="help-issues">{words}</a>{/snippet}
      </Tr>
    </p>

    <h3 class="strong">{tr('History and Undo')}</h3>
    <p class="sm">
      {tr('"Undo this task" in the side panel puts back what a task changed in your files, after asking first. Earlier tasks of the tab are under "Earlier in this tab". Everything Galamay did is in History in the Galamay app, which can undo it too. Commands cannot be undone.')}
    </p>
  {/if}
</section>

<style>
  .info {
    display: grid;
    gap: var(--gm-space-3);
    min-width: 0;
  }

  .info h3 {
    margin: var(--gm-space-2) 0 0;
    font-size: var(--gm-size-md);
  }

  .info ul {
    display: grid;
    gap: var(--gm-space-1);
    margin: 0;
    padding-left: var(--gm-space-5);
  }

  .info p {
    margin: 0;
  }

  .facts {
    display: grid;
    gap: var(--gm-space-2);
    margin: 0;
  }

  .facts dd {
    margin: 0;
  }
</style>

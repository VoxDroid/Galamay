<script lang="ts">
  // Short answers in plain words. No links out, nothing fetched.
</script>

<section aria-labelledby="help-title" class="screen">
  <h1 id="help-title" class="display d2">Help</h1>

  <section aria-labelledby="help-pairing">
    <h2 id="help-pairing" class="display d1">Pairing</h2>
    <p>
      Galamay works with its browser extension. Open the extension's side panel, choose "Pair with the app", then choose Pair under
      Settings, Pairing here and type the six digits on the extension's page. A code lasts two minutes and works once. Unpair here to
      cut the link at any time.
    </p>
  </section>

  <section aria-labelledby="help-folders">
    <h2 id="help-folders" class="display d1">Folders and access</h2>
    <p>
      An AI chat can only reach files inside the folders you grant on the Folders screen. Read only lets it look; read and write lets
      it ask to create, change, move and delete files. Removing a folder from the list deletes nothing in it.
    </p>
  </section>

  <section aria-labelledby="help-approvals">
    <h2 id="help-approvals" class="display d1">Approvals and modes</h2>
    <p>
      When the AI asks to change something, the request waits on the Approvals screen and in the extension until you answer. Nothing
      changes before that. The approval mode in Settings decides what may go ahead without asking; Manual asks every time, and Bypass
      lasts only until Galamay quits.
    </p>
  </section>

  <section aria-labelledby="help-commands">
    <h2 id="help-commands" class="display d1">Commands and processes</h2>
    <p>
      Commands are off until you turn them on for a read and write folder on the Folders screen. A command runs a program with your
      rights: it is not limited to your granted folders, can use the network, and Galamay cannot undo what it does. Each command asks
      first, except in Bypass. Settings, Processes shows what runs, with its output, and stops any of them.
    </p>
  </section>

  <section aria-labelledby="help-servers">
    <h2 id="help-servers" class="display d1">Tool servers</h2>
    <p>
      A tool server is a program on this computer, or an address, that gives the AI more tools. Add one under Settings, Tool servers;
      a program is started with your rights. Galamay cannot limit those tools to your folders or undo what they do, so each call asks
      first unless you chose "Allow without asking" for that tool. You can switch off any tool, or the whole server.
    </p>
  </section>

  <section aria-labelledby="help-history">
    <h2 id="help-history" class="display d1">History and Undo</h2>
    <p>
      History lists every task with its steps and who allowed each one. Undo puts files back as they were before a step or a whole
      task; it asks first, and an undo cannot itself be undone. Commands and calls to other programs cannot be undone.
    </p>
  </section>

  <section aria-labelledby="help-sites">
    <h2 id="help-sites" class="display d1">When a chat site changed</h2>
    <p>
      Chat sites change their pages from time to time, and the extension may then stop seeing replies or sending results. Nothing is
      changed on your computer when that happens. Reload the chat page; if it keeps failing, update the extension, and say what you saw
      on the project's page (see About).
    </p>
  </section>
</section>

<style>
  .screen {
    display: grid;
    gap: var(--gm-space-5);
    max-width: 760px;
  }

  section > section {
    display: grid;
    gap: var(--gm-space-2);
  }
</style>

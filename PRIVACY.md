# Privacy

Galamay has no accounts, no analytics, no tracking and no advertising. The
desktop app and the engine connect to nothing on the internet: the engine
listens on `127.0.0.1` for the extension, and the desktop app's window may
talk only to its own process. The extension's pages may connect only to the
engine's ports on `127.0.0.1`.

## What leaves your computer

One thing: the text the extension types into the chat on your behalf. That
text goes to the AI provider, like anything you type there yourself, and the
provider's own privacy terms apply to it. It is:

- **The instruction block**, put in front of your message in a chat: what
  Galamay is, the tools, and the paths of the folders you granted.
- **Results**, after each batch of tool calls: what the calls returned. That
  includes folder listings (names, sizes and times), the content of files
  the AI asked to read, and error messages that name paths.

Galamay reads and sends only what the AI asks for, and only inside the
folders you granted, with keys, credentials and browser profiles blocked (see
[SECURITY.md](SECURITY.md)). Still, grant only folders whose contents you
are willing to share with the provider.

On the chat page the extension shows a small chip with one word of state. It
never puts file names or file content into the page other than as the typed
text above.

## What stays on your computer

The engine's data folder is `%LOCALAPPDATA%\com.galamay.desktop\engine` for
the desktop app (or the folder given with `--data-dir=` or
`GALAMAY_DATA_DIR`), and the folder given with `--data` for `galamayd`.

| What | Where | Why |
| --- | --- | --- |
| The paired extension's origin and the link key | `pairing.json` in the data folder | So the extension and the engine recognise each other |
| Each task's id, tab, goal (the start of your message, at most 500 characters), state, reason and times, for the 1,000 most recently changed tasks | `engine-tasks.jsonl` in the data folder | The task history, also after a restart |
| A journal of every change: paths, file hashes and what was done | `journal.db` in the data folder | Undo and recovery after a crash |
| The old content of files that were overwritten | `blobs` in the data folder | Undo of an overwrite |
| Files and folders that Galamay deleted | `trash` in the data folder | Undo of a delete |
| What closing the desktop app's window does: ask, keep running in the tray, or quit | `desktop-prefs.json` in the data folder | The desktop app's own setting, changed in its Settings |
| The link key, and records of what was typed into which chat as hashes and numbers (never the text) | the extension's `chrome.storage.local` | Pairing, and never typing the same text twice |
| The side panel's switches: whether Galamay is on, the chat sites (by name) it is off on, and whether Galamay's text is collapsed in the chat | the extension's `chrome.storage.local` | Your setting, kept after the browser closes |
| The side panel's tasks, cards and approvals | the extension's `chrome.storage.session` | Kept in memory; cleared when the browser closes |

Version 1 never empties the trash or the store of old file content. They grow
with every delete and overwrite until you remove them by hand.

Anything that can read the data folder or your browser profile can read
these files, including the link key. They are protected by your operating
system account only; Galamay does not encrypt them.

## Removing your data

- **Unpair** in the desktop app makes the engine forget the link key;
  removing the pairing in the extension, or removing the extension, deletes
  its copy.
- Deleting the engine's data folder removes everything the engine and the
  desktop app stored, including the trash and the old file content, after
  which nothing can be undone any more.

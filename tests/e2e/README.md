# Galamay end-to-end and break-it tests

These tests run the real parts of Galamay together: the real engine binary
(`galamayd`, with `galamay-node` inside), the real extension (development
build) in real Chromium, the extension's mock chat page as the "AI", and a
temporary folder of real files. Every test checks the bytes on disk, not only
what the side panel or the chat says.

## Run it

```
cd tests/e2e
pnpm e2e                 # builds galamayd and the extension, runs everything
pnpm e2e -g "crash"      # extra arguments go to Playwright
```

`pnpm e2e` runs `cargo build -p galamay-engine --bin galamayd`, copies the
binary to `.out/`, builds the extension into `.out/extension` (the
extension's own `dist` is not touched), runs the specs one at a time, and
then checks that no `galamayd` or Chromium process and no temporary folder of
the run was left behind (it removes them and fails the run if it finds any).

The suite uses the Playwright and Vite that `apps/extension` already
installs (see `tsconfig.json` paths), so this package has no dependencies of
its own and needs no install. Run `pnpm install` once at the repository root
if `apps/extension/node_modules` is missing, and `npx playwright install
chromium` there if Chromium is.

A full run takes about 6 to 7 minutes on a desktop (a good part of it in tests
that wait out real timeouts, such as the engine's 30 second delivery wait).

Useful switches:

- `GALAMAY_E2E_KEEP_LOGS=1` writes each test's `galamayd` output to
  `.out/test-results/<test>/galamayd.log` even when it passes (failures
  always get one).
- `GALAMAY_E2E_SHOW_KNOWN=1` runs the tests marked as known product bugs as
  ordinary tests, so their real failure is shown.

## How a test runs

Each test gets a fresh temporary folder (`%TEMP%\galamay-e2e-t-*`) with the
engine's data folder, the browser profile and the files. `galamayd` starts on
the lowest free port of 47615 to 47624 (the extension only looks there), and
Chromium starts with the extension. The test pairs them through the
extension's pairing page with a code from `galamayd`, grants folders, queues
the AI's replies in the mock chat (`window.mockChat.enqueue`), types as the
user, clicks in the side panel (opened as a tab at its own address with
`?tab=<id>`), and reads results from what the extension typed into the chat.
The mock chat must be free on `127.0.0.1:47690`, so specs run one at a time.

If another program, such as a running Galamay desktop app, listens on a lower
port of the range and would accept this extension, the tests are skipped with
that reason, because the extension would talk to that engine first.

## What is covered

- `01-story`: a 300-file downloads folder (text, generated PNG and BMP
  images, zero-byte files, Unicode and emoji names, a case-sensitive folder
  with names that differ only by case) organized over nine steps with two
  approvals, results typed back, a prose reply ending the task, and undo from
  the side panel back to the original bytes.
- `02-flows`: taint after `fs.read`; deny with skipped follow-ups; blocked
  calls (outside the folder, `..`, sensitive names in any case, junctions out
  of and inside the folder, look-alike and Kelvin-sign folder names, an
  administrative share, reserved and bidi names, an unknown tool, the 8.3
  short name of `.ssh`); delete to the trash and overwrite with undo;
  malformed calls twice then pause; paging `fs.read` through a 40 KB
  multi-byte file; two chat tabs at once; whether `fs.list` lets the AI see
  every entry of a large folder.
- `03-crash`: `galamayd` hard-killed at six points of a 50-move batch and in
  the middle of a 300 MB copy, restarted on the same data folder, checked for
  consistency, undone, compared byte for byte; the browser closed and killed
  mid-approval; the browser closed while results are typed; the chat page
  reloaded mid-reply, mid-typing and right after a reply; the service worker
  stopped during an approval and mid-batch.
- `04-hostile-ai`: the same reply twice; a call block quoted in prose; two
  blocks; 50 and 51 calls; 600 KB and 3 MB arguments; right-to-left override
  names; results forged through file content, tool names and paths; a planted
  file that makes the AI delete everything; what a folder delete approval
  shows.
- `05-disk`: the user edits files between the change and undo; a file held
  open by another process; read-only files; the granted folder renamed, and
  deleted and made again, mid-task; files changed between the approval and
  the click (including a folder swapped for a junction); Galamay's own data
  folder inside a granted folder.
- `06-attacks`: web pages and local programs on the engine's port (foreign
  origins, other extension ids, DNS rebinding, the LAN address); frantic
  clicking of allow, deny and undo; a late click after its approval was
  withdrawn; stop mid-batch; a batch that floods the results message;
  delete, recreate, delete, then undo; moving a folder into itself; an
  NFD look-alike folder; a second Galamay engine on a lower port; a local
  program that pretends to be the engine on a lower port.

Tests marked `test.fail` document product bugs that were found; each carries
a one-line reason naming the part at fault. They pass while the bug is there
and will fail (as "unexpectedly passed") once it is fixed.

## What is not covered

- Real chat providers: only the mock chat of the development build is used.
- The desktop app's own screens (`apps/desktop`); undo of a single step and
  approvals from the app are exercised only through `galamayd` commands.
- Moves and deletes that cross volumes: this machine's other volumes hold the
  user's own data, so the suite never writes there.
- Cloud-synced placeholder files, hard links, alternate data streams on
  folders, symbolic links (which need developer mode to create), and
  platforms other than Windows (several tests use junctions, `attrib`,
  `fsutil` and Windows share modes).

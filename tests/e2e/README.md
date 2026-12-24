# Galamay end-to-end and break-it tests

These tests run the real parts of Galamay together: the real engine binary
(`galamayd`, with `galamay-node` inside), the real extension (development
build) in real Chromium, the extension's mock chat page as the "AI", and a
temporary folder of real files. Every test that changes files checks the
bytes on disk, not only what the side panel or the chat says.

## Run it

```
cd tests/e2e
pnpm e2e                 # builds galamayd and the extension, runs everything
pnpm e2e -g "crash"      # extra arguments go to Playwright
pnpm build               # only builds the extension into .out/extension
```

`pnpm e2e` (and `pnpm test`, the same script, `scripts/run.ts`) runs
`cargo build -p galamay-engine --bin galamayd`, copies the binary to
`.out/`, builds the extension into `.out/extension` (the extension's own
`dist` is not touched), runs the specs one at a time with the Playwright of
`apps/extension`, and then checks that no `galamayd` or Chromium process and
no temporary folder of the run was left behind, removing any it finds.

Exit code: the cargo build's own code if that build fails; otherwise
Playwright's code if a test failed; 3 if every test passed but something was
left behind; 0 when all passed and nothing was left.

What a run leaves in `.out/` (ignored by git): `galamayd.exe`, the
`extension` build, `results.json` (Playwright's JSON report) and
`test-results/` (a folder for each failed test, holding its
`galamayd.log` and Playwright's error context). Running Playwright directly
works once `pnpm e2e` has put `galamayd.exe` and the extension in place
(`pnpm build` alone refreshes only the extension); the setup stops with a
message saying so otherwise.

This package has no dependencies of its own and needs no install. Playwright
finds `@playwright/test` and `@noble/curves` through the `paths` in
`tsconfig.json`, which point into `apps/extension/node_modules`; Vite is
reached through the extension's own build script
(`apps/extension/scripts/build.ts`), and the mock chat comes from
`apps/extension/test/mock-chat`. Run `pnpm install` once at the repository
root if `apps/extension/node_modules` is missing, and `npx playwright
install chromium` there if Chromium is.

A full run takes about 11 to 12 minutes on a desktop. Much of it is spent
waiting out real time limits: the two minutes a pairing code lives, the
engine's 30 second delivery wait, and the 10 seconds a pairing exchange may
run.

`GALAMAY_E2E_KEEP_LOGS=1` writes each test's `galamayd` output to
`.out/test-results/<test>/galamayd.log` even when it passes (failures always
get one).

`scripts/hands-on.ts` is not a test. It is for checking by hand what no
suite covers: the real desktop app paired with the real extension. Run it
with `node tests/e2e/scripts/hands-on.ts` from the repository root (build
the extension first with `pnpm build:dev` in `apps/extension`). It starts the
mock chat on 47690 and a visible Chromium with
`apps/extension/dist/development`, opens the mock chat and its side panel in
two windows, makes `%PUBLIC%\galamay-hands-on\Downloads` with about 30 small
files, and prints `READY`. It starts no engine and never uses 47615 to
47624; start the desktop app yourself with
`--data-dir=%PUBLIC%\galamay-hands-on\data`. Commands go one JSON object per
line into `%PUBLIC%\galamay-hands-on\cmd.jsonl`, one result per line comes
back in `out.jsonl` beside it: `pair` (with `code`), `say` (`text`),
`reply` (`calls`, `prose`), `reply_text` (`text`), `panel`, `chat`, `click`
(`target`: `allow`, `deny`, `undo` or `stop`; `hold`: true), `shot`
(`name`, saved in `shots`) and `quit`. The file header of the script lists
them with examples.

## How a test runs

Every test folder is made under one root, `%PUBLIC%\galamay-e2e-suite`
(`C:\Users\Public\galamay-e2e-suite` on most machines), so no path the tests
use or print holds the name of the user running them. Each test gets a fresh
folder `t-*` there with the engine's data folder, the browser profile and the
files; the root is removed at the end of the run when it is empty.

`galamayd` starts on the lowest free port of 47615 to 47624 (the extension
only looks there), and Chromium starts with the extension. The test pairs
them through the extension's pairing page with a code from `galamayd`,
grants folders, queues the AI's replies in the mock chat
(`window.mockChat.enqueue`, or a small script that reads the results it was
given and answers like an AI would), types as the user, clicks in the side
panel (opened as a tab at its own address with `?tab=<id>`; delete and
replace buttons are held, as a person holds them, for at least 700 ms and
until they have done their work), and reads results from what the extension
typed into the chat. The mock chat needs `127.0.0.1:47690`, so specs run
one at a time, and the suite cannot run while anything else holds that port
(the extension's own browser tests use it too): the run then stops before
the first test with a message naming the port.

The suite never lets its extension talk to an engine it did not start: if
another program, such as a running Galamay desktop app, listens on a lower
port of the range and accepts this extension, the test waits up to a minute
for it to go and is otherwise skipped with that reason. If another program
takes the port `galamayd` picked while it starts, `galamayd` is started
again on the next free port (up to five times) and the test notes it. The
`07-link` tests that put a program of their own, or a second engine, on
another port of the range are skipped, with that reason, if another program
takes that port before they can start on it. On Windows no other test is
skipped.

## What is covered

- `01-story`: a 300-file downloads folder (text, generated PNG and BMP
  images, zero-byte files, Unicode and emoji names, a case-sensitive folder
  with names that differ only by case) listed over two pages (the second
  asked for by the offset the first names) and organized over nine steps
  with two approvals, results typed back, a prose reply ending the task, the
  side panel showing the end within 15 seconds of the extension knowing it,
  and undo from the side panel back to the original bytes.
- `02-flows`: taint after `fs.read`; deny with skipped follow-ups; blocked
  calls (outside the folder, `..`, sensitive names in any case, junctions out
  of and inside the folder, look-alike and Kelvin-sign folder names, an
  administrative share, reserved and bidi names, an unknown tool, the 8.3
  short name of `.ssh`); delete to the trash and overwrite with undo, each
  asking every time ("for the rest of this task" is not offered, and the
  engine refuses it for a delete or an overwrite);
  malformed calls twice then pause; paging `fs.read` through a 40 KB
  multi-byte file; two chat tabs at once; an AI that follows the `offset`
  each `fs.list` page names through a folder of 450 files and sees every
  entry once, and a `page` argument refused as `blocked` with a pointer to
  `offset`.
- `03-crash`: `galamayd` hard-killed at six points of a 50-move batch and in
  the middle of a 300 MB copy, restarted on the same data folder, checked for
  consistency, undone, compared byte for byte; the browser closed and killed
  mid-approval (the old `call_ids` form of `decide` is refused, a decision
  with the offered preview counts once); the browser closed while results are
  typed; the chat page reloaded mid-reply, mid-typing and right after a
  reply; the service worker stopped during an approval and mid-batch; and,
  with the test as the extension, replies reported again to a `galamayd`
  that was killed and restarted (one with calls, a malformed one, and the
  first turn again with other text but the same call ids): none is acted on,
  the other text is answered `turn_used` and nothing else is answered, while
  a new reply in the same chat is; and, with the test as the app, a message
  delivered before the browser restarts and sent again after it, which is
  answered as delivered and not typed again.
- `04-hostile-ai`: the same reply twice; a call block quoted in prose; two
  blocks; 50 and 51 calls; a write of 300 KB of UTF-8, as long as a reply
  may be; a 3 MB reply (not read, the AI
  and the user are told, no approval offered); right-to-left override names;
  results forged through file content, tool names and paths; a planted file
  that makes the AI delete everything (the delete is not offered "for the
  rest of this task"); what a folder delete approval shows
  (exact counts, sample and bytes, in the engine and the side panel).
- `05-disk`: the user edits files between the change and undo; a file held
  open by another process; read-only files; the granted folder renamed, and
  deleted and made again, mid-task; files changed between the approval and
  the click (including a folder swapped for a junction); Galamay's own data
  folder inside a granted folder.
- `06-attacks`: web pages and local programs on the engine's port (foreign
  origins, other extension ids, DNS rebinding, the LAN address); frantic
  clicking of allow, deny and undo; a late click after its approval was
  withdrawn; stop mid-batch; a batch that floods the results message;
  delete, recreate, delete, then undo; moving a folder into itself; an NFD
  look-alike folder.
- `07-link` (link version 3, docs/protocol.md sections 2 and 3): the
  suite's own CPace and session proofs (`lib/link.ts`, both sides of the
  exchange) checked value by value against
  `crates/galamay-protocol/fixtures/link/vectors.json`.
  - Session exchange: programs on an earlier port that answer `hello` with no
    key, a recorded `challenge`, the extension's own nonce, or `welcome` and
    no challenge (no proof, no chat data, the pairing kept); a relay of
    session frames (the proof names the engine's port, so the extension never
    sends `prove` through it); programs that pretend to be the extension with
    wrong, reflected and replayed proofs, out-of-place messages (pairing
    steps included; each answered with one error naming it, then 1008), a
    second `hello` and bad nonces, while the real session goes on untouched;
    clients of link versions 1 and 2; and `synced` right after `welcome`.
  - Pairing: a program posing as the engine on an earlier port that runs the
    whole exchange with a guessed code (its tag check fails, its recorded
    half of the exchange replayed at the real engine is refused with
    `bad_code`, its key opens nothing, the extension moves on and pairs with
    the real engine); a relay of pairing messages to the real engine, with the
    extension's origin and with another one (the engine refuses the tag, one
    attempt is spent, the extension then pairs directly); five exchanges
    that start and never finish (a sixth is refused with `all_started`, four
    closed connections leave the code open, the fifth is ended by the
    engine at its 10 seconds and the app is told `attempts` at that moment);
    `pair` beyond its rate (`busy` and 1013, the extension's wording, and no
    attempt counted: four wrong tags later the user's code still pairs); a
    `pair_share` sent after its code was replaced, or cancelled and a new
    one opened (told `replaced` or `cancelled`, closed with 1008, and the
    open code still takes four wrong tags and then pairs); a pairing cut
    between `paired` and `hello`, on the engine (closed; left silent, closed
    with a bare 1008 about 10 seconds after `paired`; a new code before the
    `hello`, which is told `replaced`; a `hello` in time and the right
    `prove` after the pending pairing's 10 seconds, which is told
    `unfinished`, the app having been told at those 10 seconds; nothing
    stored in any of them) and in the extension (an engine that knows the code cuts the connection at `hello`:
    "Pairing did not complete", the earlier key kept, the real engine's code
    untouched); a pairing cut after `prove` (the extension keeps both keys,
    and, while no engine answers, keeps them; the engine's next proof
    settles them, whether the engine holds the earlier key, the newer one, or
    the newer one was the first pairing);
    pairing records of versions 1 and 2 on both sides (warning, "pair
    again", the old secret removed, only a version 3 key stored afterwards);
    pairing beside another, unpaired engine on a lower port; another engine
    appearing on a lower port; wrong codes (`bad_code` four times, the fifth
    failure answered and reported as `attempts`, then `none_open`); a code
    typed after its two minutes; and what each side stores.
  - The capture attempt of the link version 2 review, now an ordinary test: a
    flood holds every connection slot of the real engine with pairing
    exchanges (and adds bare connections) while a program waits on the next
    port with the engine side of the exchange and a guess. Over up to three
    tries the user either pairs with the real engine or is told that pairing
    did not complete because a program failed the pairing check; the
    program's guess fails every time and its keys open nothing; the
    recorded exchange replayed at the real engine is refused;
    and the code's attempt count is checked exactly (the wrong tags it takes
    to void the code are five minus the replay minus any exchange the
    extension had with the real engine, read from the extension's own log).
    With the flood gone the user pairs.
- `08-approvals`: decisions bound to the preview they were offered with
  (made-up, swapped, mixed, duplicated, short and stale previews decide
  nothing); a batch of 50 folder deletes whose previews are at the limits
  (paths shortened with a note, full samples, over 1 MB in all), so the
  approval arrives in parts: decided across parts (each call answered in
  the panel leaves the sheet once the engine has settled it, and the rest
  arrive again, in parts), stopped between parts, and with `galamayd`
  killed between parts (no approval left in the panel); calls answered in
  the desktop app (through `galamayd`'s `decide`) while the panel shows
  them: the panel offers only what still waits, "allow all" counts only
  those, no error code of the link is shown, the last call allowed in the
  panel runs all three, and undo restores; a call denied in the panel
  beside one allowed "for the rest of this task" (denied when the batch
  runs, while a later write runs on the grant); a reply the page writes
  anew for a turn already acted on (nothing runs, the panel says so in plain
  words, the waiting approval is unchanged); Enter pressed on Galamay's
  results while they wait in the composer (sent once, never taken for the
  user's message); replies exactly at 170,000
  characters, one over, and 3,000,000 (two in a row pause the task); a folder
  of exactly 100,000 entries before a delete, then one entry more; `fs.list`
  walked while the folder changes; a path that really holds the text
  `\u{202E}` next to a name with the real character; the task record after a
  kill and after an orderly stop; copying a folder; undo with 150 failures;
  a user message longer than a reply may be; a grant that would make the
  instructions longer than 100,000 characters; paths of thousands of
  characters in a read error and in two refusals, each shown in 512
  characters at most with its start, its end and its full length; and text
  typed in the composer that only looks like the instruction block, with
  the real block still put in front of it, once.

No test is marked as expected to fail. A test that finds a product bug fails
plainly; the assertion's message says what is wrong.

## What is not covered

- Real chat providers: only the mock chat of the development build is used.
- The desktop app's own screens (`apps/desktop`); undo of a single step and
  approvals from the app are exercised only through `galamayd` commands.
- A pairing cut between `paired` and `hello`, or after `prove`, on the way
  between the real extension and the real engine: nothing can stop that one
  connection at that moment from outside. The cut is made on each side
  separately instead: by the test's own exchange with the real engine, and
  by an engine of the test's that knows the code, towards the real
  extension. The engine holding the newer key after a cut is set up by the
  test's own pairing, with the extension's storage written as such a cut
  leaves it. So the pairing page's "the Galamay app kept the new pairing"
  and the "Pairing not confirmed yet" status are not produced, and neither is
  an engine that cannot save a pairing (`internal` after `prove`).
- An offline search of all codes against a recorded exchange: CPace gives a
  recorder nothing to test codes against, so the tests show the one guess
  failing and the replay refused instead.
- An engine that answers `bad_version` because it is older: there is no
  older engine to run, so the extension's "needs an update" result is not
  produced.
- Folder contents with `complete: false` in an approval: a folder of more
  than 100,000 entries, or with a part that cannot be read, is refused when
  the delete is planned, so such contents never reach an approval.
- The `\u{5C}` escape of a backslash in a name: Windows names cannot hold a
  backslash, so a path with the text `\u{202E}` is a folder and a name.
- Replies of many more megabytes than 3: the mock chat keeps its whole
  conversation in the page's session storage, which holds about 5,000,000
  characters.
- Moves and deletes that cross volumes: the suite only writes under its own
  root on the system drive.
- Cloud-synced placeholder files, hard links, alternate data streams on
  folders, and symbolic links on Windows (which need developer mode to create).
- macOS, and on Linux what only Windows has (junctions, `attrib`, `fsutil` and
  Windows share modes).

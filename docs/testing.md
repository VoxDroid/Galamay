# What the tests cover, and what they do not

The tests go through every line, branch, region and function of the program's
own code, on Windows, Linux and macOS together. A check on GitHub measures it for
every pull request and fails when something new is left out. This page says how it
is counted, and what the number does not say.

A covered line is a line that ran during a test. It is not a line that is
proven right. The tests here check what the program does, not only that it runs,
but a full number is still no promise.

## The numbers

On 2026-12-24 every one of them ran. This is how many there are, rounded. Test code
is left out of the count, and code that is compiled twice, for two test programs,
counts once.

| Part | Lines | Branches | Regions | Functions |
| --- | --- | --- | --- | --- |
| `crates/galamay-protocol`: the messages and the calls in a chat's reply | 3,200 | 580 | 3,500 | 320 |
| `crates/galamay-node`: files, commands, rules, undo | 21,100 | 6,500 | 26,300 | 2,300 |
| `crates/galamay-engine`: tasks, approvals, tool servers, the link | 25,900 | 5,500 | 29,800 | 3,700 |
| `apps/desktop/src-tauri`: the desktop app's own Rust code | 3,700 | 490 | 4,500 | 990 |
| `apps/desktop/src`: the window | 11,300 | 3,800 | | 3,800 |
| `apps/extension`: the browser extension | 12,300 | 8,600 | | 2,500 |
| `i18n/src`: the languages | 260 | 200 | | 35 |

A region is a piece of a line that can run by itself; only the Rust tools count
them. For the window, the extension and the languages, "lines" are statements.

## How it is counted

**Three systems count as one.** Some code runs only on Windows, some only on Linux
or macOS. What ran on any of the three counts as run. So a number from one
computer is lower: on Windows alone, the parts for the other two are missing.

**There is no list of exceptions.** `scripts/coverage/gaps.ts` leaves out test
code and nothing else, and no part of the code is marked to be skipped.

**Failures are caused on purpose.** A full disk, a file another program holds or a
database that breaks between two statements cannot be asked for from outside. The
file handling has points where a test can make a step fail. They are in test builds
only, and `scripts/release/no-faults.ts` stops a release that has them.

**The real clipboard, screen, tray, notifications and folder dialog**, and the
start of the program itself, are used only by tests that are switched off. The
check on GitHub runs them on machines that are thrown away afterwards, so a test
run on your computer never touches yours.

## What is not measured

- The scripts in `scripts` and `i18n/scripts`: tools for making Galamay, not a part
  of it.
- What Svelte and the build make from the source.
- What the real-window and the browser suites reach on top of the unit tests.

## What the numbers do not say

- Some lines run in a test that cannot see all of what they do: that the updater
  calls the engine's stop before an installer starts, and that a click on the tray
  icon arrives. The tests check that both are connected, not the click or the
  installer itself.
- The chat sites change their pages without notice. The tests use recordings of
  the pages; [providers.md](providers.md) says what was tried on the real sites,
  and when.
- Linux was tried on a server, and macOS only by the tests.
- The tests talk only to servers on their own computer, never to the internet.
- The translations were made by a computer. The tests check that every sentence
  is there and that its placeholders fit, not that it reads well.
- When Galamay itself crashes on Linux or macOS, the commands it started go on.
  On Windows they end with it.

## Measuring it yourself

The Rust parts need the nightly compiler for the branches, and
[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov):

```
cargo +nightly llvm-cov --branch --workspace --no-fail-fast --json --output-path rust.json
```

In `apps/extension`, `apps/desktop` and `i18n`:

```
pnpm coverage
```

This lists every place that did not run, from one or more of these files:

```
node scripts/coverage/gaps.ts --list rust.json apps/extension/coverage/coverage-final.json
```

`cargo llvm-cov` has a summary of its own. It counts generic code once for every
type it is made for, and code compiled for two test programs twice, so it shows
lower numbers.

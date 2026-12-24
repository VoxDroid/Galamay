# What the tests cover, and what they do not

The goal is that the tests go through every line and every branch of the
program. They do not yet. This page says how far they get, what is left and why,
so that nobody has to take a badge's word for it.

A covered line is a line that ran during a test. It is not a line that is
proven right. The tests here check what the program does, not only that it runs,
but a high number is still no promise.

## The numbers

Measured on Windows on 2026-12-24, on the code of version 0.4.0. Test code is
left out of the count. Code that is compiled twice, for two test programs, counts
once.

| Part | Lines | Branches | Regions | Functions |
| --- | --- | --- | --- | --- |
| `crates/galamay-protocol`: the messages and the calls in a chat's reply | 99.6 % | 99.8 % | 99.6 % | 99.4 % |
| `crates/galamay-node`: files, commands, rules, undo | 97.5 % | 97.2 % | 97.6 % | 97.7 % |
| `crates/galamay-engine`: tasks, approvals, tool servers, the link | 96.7 % | 93.2 % | 96.4 % | 96.3 % |
| `apps/desktop/src-tauri`: the desktop app's own Rust code | 77.3 % | 74.7 % | 82.2 % | 84.1 % |
| `apps/desktop/src`: the window | 99.9 % | 96.8 % | | 100 % |
| `apps/extension`: the browser extension | 99.7 % | 98.3 % | | 99.9 % |
| `i18n/src`: the languages | 100 % | 100 % | | 100 % |

A region is a piece of a line that can run by itself; only the Rust tools count
them. For the window and the extension, "lines" are statements. Not measured: the
scripts in `i18n/scripts` and `scripts`, and what the real-window and browser
suites reach on top of the unit tests.

## What is left

**Guards that cannot trigger.** The largest group in the engine and the node. A
task, a tab or a card that was looked up a moment ago is looked up again, and the
code says what happens if it were gone. A path always has a parent there; a text
was already checked when the call was read. They stay, because they cost nothing
and catch a mistake in a later change. Many were followed one by one to be sure;
others only look like it, and one of them may turn out to be a way in after all.
Most of `core.rs`, `core/programs.rs`,
`procs.rs`, `ops.rs`, `node.rs`, `policy.rs` and `undo.rs` that is left is this.

**Failures of the system.** A disk that is full in the middle of a write that
just succeeded, a random number the system refuses to give, a database that
breaks between two statements, a program that vanishes between a check and its
start. The tests cause many such failures on purpose, at every point where a
change to a file can be cut off. What is left cannot be caused from outside:
parts of `durable.rs`, `db.rs`, `sqlite.rs`, `ops/archive.rs`, `callstore.rs`,
`taskstore.rs`, `mcp/client.rs` and `link.rs`.

**Code for another system.** The numbers are from Windows. The code for Linux and
macOS in `command.rs`, `childenv.rs`, `paths.rs`, `allow.rs`, `procs.rs`,
`hooks.rs` and `extras/grab.rs` counts as missed there. The same tests run on
Linux and macOS for every pull request, but nothing is measured on them.

**The real clipboard and screen.** `extras/real.rs` reads and writes the
clipboard and takes pictures of the screen. The tests use stand-ins, so that a
test run never touches yours.

**The app around the window.** Making windows, the tray, notifications, starting
with the system, opening a page in the browser and installing an update need a
real desktop: most of `shell.rs`, `updates.rs`, `opener.rs`, `autostart.rs` and a
part of `commands.rs` and `notify.rs`. The real-window tests go through some of
it, and the rest is tried by hand before a release.

**Waits that take too long for a test.** Time limits of 30 seconds and more in
`hooks.rs`, `mcp/client.rs` and `procs.rs`, where the clock cannot be moved.

**The network outside.** A redirect from a real internet server to this computer,
and a name that changes its address between two requests, in `web/net.rs` and
`web/mod.rs`. The tests talk only to servers on this computer.

**Ways no input reaches.** In the window and the extension, mostly fallbacks the
type checker or the Svelte compiler asks for.

## What the numbers do not say

- The chat sites change their pages without notice. The tests use recordings of
  the pages; [providers.md](providers.md) says what was tried on the real sites,
  and when.
- Linux was tried on a server, and macOS only by the tests.
- The translations were made by a computer. The tests check that every sentence
  is there and that its placeholders fit, not that it reads well.
- When Galamay itself crashes on Linux or macOS, the commands it started go on.
  On Windows they end with it.

## Measuring it yourself

The Rust parts need the nightly compiler for the branches, and
[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov):

```
cargo +nightly llvm-cov --branch --workspace --no-fail-fast --html
```

Its own summary counts generic code once for every type it is made for, and code
compiled for two test programs twice, so it shows lower numbers than the table.

In `apps/extension`, `apps/desktop` and `i18n`:

```
pnpm coverage
```

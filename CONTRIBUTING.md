# Contributing

Thanks for helping. Bug reports and pull requests are welcome. Please read
the [Code of Conduct](CODE_OF_CONDUCT.md) first.

## Before you start

- For anything larger than a small fix, open an issue first so we can agree
  on the approach.
- Security problems go to [SECURITY.md](SECURITY.md), not to public issues.
- [docs/protocol.md](docs/protocol.md) is the contract between the parts.
  A change to behaviour it describes changes the document in the same pull
  request, so the two stay equal. Its safety rules (scopes, protected paths,
  approvals, the journal, the authenticated link) are not loosened to make a
  feature easier.
- Galamay works only while the user is present on the chat page. Changes that
  sign in for the user, solve captchas or disguise scripted input as human
  input will not be merged.

## Setting up

The prerequisites, with the versions the repository needs, are in the
[README](README.md#prerequisites). Then, at the repository root:

```
pnpm install
cargo check --workspace
```

Each app is worked on from its own folder: `apps/extension` and
`apps/desktop`. The README's "Build and run" section has the commands for
each part.

## Checks

From the repository root:

```
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

In `apps/extension`:

```
pnpm typecheck
pnpm lint
pnpm test
pnpm e2e          # Playwright in Chromium
```

In `apps/desktop`, `pnpm check` runs every check of the app in order, from
the emoji check to the real-window tests (see its
[README](apps/desktop/README.md)). In `tests/e2e`, `pnpm e2e` runs the
end-to-end suite (see its [README](tests/e2e/README.md)). A pull request
must leave no line, branch, region or function of the program without a test;
[docs/testing.md](docs/testing.md) says how that is measured.

In `i18n`, `pnpm check --complete` and `pnpm test`. A new or changed text of
the window or the side panel needs its translations, or the check on GitHub
fails ([docs/translating.md](docs/translating.md)).

From the repository root, after `pnpm install --frozen-lockfile`, this checks
that `THIRD-PARTY-LICENSES.md` is what the lockfiles produce (see "Third-party
licences" below):

```
node --test scripts/third-party-licenses.test.ts
```

The browser and end-to-end tests use fixed local ports (47615 to 47624, 47690
and 47691), so run one suite at a time and close a running Galamay app first.
GitHub runs the quick checks on every pull request (`.github/workflows/ci.yml`)
but not these browser suites: run them yourself.

## Third-party licences

`THIRD-PARTY-LICENSES.md` lists every library Galamay uses, with its version,
licence and source, and puts anything outside the accepted licences (MIT,
Apache-2.0, BSD, ISC, Zlib, Unicode, MPL-2.0, CC0, BSL-1.0, BlueOak,
CDLA-Permissive-2.0, and OFL for fonts) under "Needs a decision" at
the top. It is generated, never edited by hand. Whenever `Cargo.lock` or
`pnpm-lock.yaml` changes, run this from the repository root (it needs `cargo`
and a finished `pnpm install --frozen-lockfile`) and commit the result:

```
node scripts/third-party-licenses.ts
```

`node scripts/third-party-licenses.ts --check` exits with 1 when the file is
out of date. The script reads `cargo metadata`, `pnpm-lock.yaml` and the
`package.json` of each installed package; it installs nothing and changes no
dependency. A new dependency under a licence that is not accepted needs a
decision before it is added.

## Style

- Rust is formatted with `cargo fmt`; `unsafe` code is forbidden in the
  workspace, and Clippy warns on `unwrap` and `expect`.
- TypeScript is strict; Svelte 5 runes only. ESLint runs with no warnings
  allowed.
- No emoji anywhere: not in the interface, the docs, code comments or commit
  messages. The desktop app checks its own files (`pnpm check:emoji`) and the
  extension has a test for it.
- Interface text is plain and specific. Visual rules, tokens and glyphs are
  in [docs/design.md](docs/design.md); glyphs come from `design/icons/out/`
  and are drawn in Blender, never taken from an icon pack.
- Text that comes from the AI, the engine or the disk is shown as text, never
  as markup, with hidden characters escaped.
- Commit messages start with the part they change (`Engine:`, `Node:`,
  `Extension:`, `Desktop:`, `e2e:`) and say plainly what changed.

## Pull requests

- Keep them focused; one change per pull request.
- Add or update tests. A change to the link, the parser or the file tools
  needs a test that would have failed before it.
- Update `CHANGELOG.md` under Unreleased.
- Attach screenshots for visible changes. The test suites regenerate the ones
  under `apps/extension/test/screenshots` and `apps/desktop/test/screenshots`.

## Licence of contributions

Galamay is licensed under MIT OR Apache-2.0. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in the work
by you, as defined in the Apache-2.0 license, shall be dual licensed as
above, without any additional terms or conditions.

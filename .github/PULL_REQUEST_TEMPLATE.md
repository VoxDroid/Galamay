## What and why

<!-- What does this change, and why? Link the issue: Closes #123 -->

## How it was tested

- [ ] `cargo test --workspace` passes, and `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` are clean
- [ ] `pnpm typecheck`, `pnpm lint` and `pnpm test` pass in `apps/extension` (for extension changes)
- [ ] `pnpm check` passes in `apps/desktop` (for desktop app changes)
- [ ] `pnpm check --complete` passes in `i18n` (for new or changed texts)
- [ ] `pnpm e2e` passes in `apps/extension` or `tests/e2e` (for changes to the link, the loop or the panel)
- [ ] Tried by hand on Windows

## Checklist

- [ ] `docs/protocol.md` updated in this pull request if behaviour it describes changed
- [ ] The safety rules (granted folders, protected paths, approvals, journal and undo, the authenticated link) are untouched or still hold
- [ ] No emoji in code, text or commit messages
- [ ] Screenshots attached for visible changes
- [ ] `CHANGELOG.md` updated under Unreleased

# Changelog

All notable changes to Galamay. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

Nothing has been released yet. The packages carry version 0.1.0, which has
not been published. What exists so far:

### Added

- The protocol, version 1: the local link, pairing, the wire messages, the
  tool-call format, the text put into the chat, the tools, the scope rules,
  the journal and the task rules ([docs/protocol.md](docs/protocol.md)).
- `galamay-protocol`: wire types, the tool-call parser, the chat text, and
  the CPace pairing and session proofs, with shared test vectors.
- `galamay-node`: granted folders recognised by their identity on disk,
  protected paths, the file tools `fs.list`, `fs.stat`, `fs.read`,
  `fs.mkdir`, `fs.write`, `fs.copy`, `fs.move` and `fs.delete`, a
  write-ahead journal in SQLite, undo of a task or a step, and recovery after
  a crash.
- `galamay-engine`: the WebSocket link on `127.0.0.1`, pairing by a six-digit
  code, tasks, approvals and results, and `galamayd`, which drives the
  engine over JSON lines.
- The browser extension for Chrome and Edge: the side panel with cards,
  approvals and undo, the pairing page, and a mock chat provider in the
  development build. The production build supports no chat site yet.
- The desktop app on Tauri 2: status, pairing, granted folders, approvals,
  history and undo.
- End-to-end tests with the real engine, the real extension in Chromium, the
  mock chat and real files.
- The app icon, the UI glyphs, the design tokens and the bundled fonts.
- Licensed under MIT OR Apache-2.0.

---
status: accepted
date: 2026-12-24
decision-makers: Tobias Unger
---

# Provide a Language Server as a Subcommand of the CLI

## Context and Problem Statement

Authors see findings only after running the CLI or in CI. Editors can show
them while an ADR is written, and offer the existing fixes, through the
Language Server Protocol (LSP). How should madrguard provide a language
server, and what should it be built on?

## Decision Drivers

* The core stays free of I/O, and the engine and the rules do not change.
* Editor and CLI must select the same files and report the same findings.
* Installing madrguard should be enough; no second program to distribute.
* An editor must not cause network requests while someone is typing.

## Considered Options

* A subcommand `madrguard lsp`, built on `lsp-server`
* A subcommand `madrguard lsp`, built on `tower-lsp-server`
* A separate executable
* A server in JavaScript on top of the WebAssembly bindings

## Decision Outcome

Chosen option: "A subcommand `madrguard lsp`, built on `lsp-server`", because
release archives and the container image then contain the server without
further artifacts, and because a synchronous message loop fits an analysis
that is synchronous itself.

* `madrguard-lsp` holds the protocol: open texts, projects, and the conversion
  of positions, URIs, findings and fixes.
* `madrguard-fs` holds what both native front ends need: finding the project,
  discovering files and answering the engine's requirements from disk. It was
  part of the CLI. The server cannot depend on the CLI, which starts it.
* The whole project is analyzed after each pause in typing, so that findings
  about links and duplicate numbers are right. Findings are shown for open
  documents only. Unsaved texts take precedence over files.
* Without `madrguard.toml`, only files with a number, such as
  `0001-use-rust.md`, are checked. The default `files.include` matches every
  Markdown file, which suits a directory given to the CLI but would mark up
  every README in an editor.
* External links are never checked, even if `links.network` is set.
* Skipped checks are not shown, because they are not findings.
* Positions are counted in UTF-16 code units, or in bytes if the client offers
  UTF-8.

### Consequences

* Good, because every editor with LSP support can use madrguard.
* Good, because editor and CLI share discovery, engine and fixes.
* Neutral, because the CLI's discovery code moves to a crate of its own.
* Bad, because the CLI gains the dependencies `lsp-server` and `lsp-types`.
* Bad, because the effort of an analysis grows with the project, not with the
  change.

### Confirmation

Protocol tests run complete sessions over an in-memory connection. A CLI test
runs `madrguard lsp` as a process. The behavior in a particular editor is not
tested automatically.

## Pros and Cons of the Options

### A subcommand `madrguard lsp`, built on `lsp-server`

* Good, because it is small, synchronous and maintained with rust-analyzer.
* Bad, because the message loop and its dispatch are our own code.

### A subcommand `madrguard lsp`, built on `tower-lsp-server`

* Good, because dispatch and concurrency are provided.
* Bad, because it brings an asynchronous runtime into a synchronous task, and
  its current version is a release candidate.

### A separate executable

* Good, because the CLI stays free of the protocol.
* Bad, because releases, container image and installation double.

### A server in JavaScript on top of the WebAssembly bindings

* Good, because it suits a Visual Studio Code extension.
* Bad, because it needs Node.js and a second implementation of file discovery.

## More Information

* [Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
* [ADR 0003](0003-separate-core-from-platform-io.md) separates the core from I/O.
* [ADR 0007](0007-use-structured-diagnostics.md) defines spans and positions.

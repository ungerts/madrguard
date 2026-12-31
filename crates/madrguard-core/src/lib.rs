//! # madrguard-core
//!
//! The format-independent analysis engine of madrguard, a linter for
//! Architectural Decision Records (ADRs).
//!
//! The crate performs no I/O: it never reads or writes files, prints, or
//! accesses the network. Callers supply documents and project knowledge in
//! memory through a [`Workspace`] and receive a structured [`Report`]. This
//! keeps the core deterministic, testable, and compatible with
//! `wasm32-unknown-unknown`.
//!
//! ```
//! use madrguard_core::{Config, Linter, RelPath, SourceDocument};
//!
//! let linter = Linter::new(Config::default()).expect("default configuration is valid");
//! let document = SourceDocument::new(
//!     RelPath::new("docs/decisions/0001-use-postgresql.md").expect("valid path"),
//!     "# Use PostgreSQL\n\n## Context and Problem Statement\n\nWhich database?\n",
//! );
//! let report = linter.check_document(document);
//! let ids: Vec<_> = report.diagnostics.iter().map(|d| d.rule_id.as_str()).collect();
//! assert_eq!(ids, ["MG103", "MG104"]);
//! ```
//!
//! For a whole project, build a [`Workspace`], ask the linter for its
//! [`Requirements`] (unknown paths, documents, directory listings, URLs),
//! satisfy them, and call [`Linter::check_workspace`].
//!
//! ## Supported API
//!
//! What this documentation shows is the supported API; everything else is
//! internal and not accessible. Before version 1.0, a release can still change
//! it. The changelog then names the change and how to adapt.
//!
//! | Module | Supported | Use |
//! |---|---|---|
//! | [`engine`] | [`Linter`], [`Analysis`] | run the rules |
//! | [`workspace`], [`resources`] | [`Workspace`], [`Requirements`], [`ResourceResults`] | what the caller knows about the project, and what the linter asks for |
//! | [`diagnostics`] | [`Report`], [`Diagnostic`], [`Fix`], [`apply_fixes`] | findings, skipped checks, failures, fixes |
//! | [`source`], [`date`] | [`SourceDocument`], [`RelPath`], [`Span`], [`CalendarDate`] | documents, project paths, positions, dates |
//! | [`input`], [`output`] | all | input from JSON or JavaScript; reports as JSON, SARIF and GitLab Code Quality; rule listings |
//! | [`config`] | [`Config`] and its sections | settings; **extensible**: assign fields, struct expressions do not compile |
//! | [`rules`] | [`registry`](rules::registry), [`find`](rules::find), [`RuleMeta`](rules::RuleMeta) | **for reading**: rules cannot be created outside this crate |
//! | [`formats`], [`model`] | [`parse`](formats::parse), [`Adr`](model::Adr) | the content of one ADR, **for reading** |
//!
//! Internal are the contract between rules and engine (checks, needs, contexts,
//! sink, rule-side findings), the syntax trees of the parsers, and the
//! classification of links. This does not compile:
//!
//! ```compile_fail,E0603
//! use madrguard_core::rules::Sink;
//! ```

pub mod config;
pub mod date;
pub mod diagnostics;
pub mod engine;
pub mod formats;
pub mod input;
mod links;
pub mod model;
pub mod output;
pub mod resources;
pub mod rules;
pub mod source;
mod text;
pub mod workspace;

pub use config::{Config, ConfigError};
pub use date::CalendarDate;
pub use diagnostics::{Diagnostic, Fix, Report, Severity, TextEdit, apply_fixes};
pub use engine::{Analysis, Linter};
pub use formats::InputFormat;
pub use resources::{Requirements, ResourceOutcome, ResourceResults};
pub use source::{RelPath, SourceDocument, Span};
pub use workspace::Workspace;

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
//! ## Architecture
//!
//! * [`source`]: documents, byte spans, line/column conversion, project paths;
//! * [`formats`]: format detection and parsers (MADR and YADR);
//! * [`model`]: the normalized, format-independent ADR model;
//! * [`rules`]: rule metadata and the static registry;
//! * [`engine`]: rule execution;
//! * [`diagnostics`]: findings, skipped checks, failures, fixes;
//! * [`config`]: typed and validated configuration;
//! * [`date`]: calendar dates, such as the current date supplied by callers;
//! * [`workspace`] and [`resources`]: project knowledge supplied by callers;
//! * [`input`]: deserializable input shared by front ends without a disk;
//! * [`output`]: serializable report and rule listings shared by front ends.

pub mod config;
pub mod date;
pub mod diagnostics;
pub mod engine;
pub mod formats;
pub mod input;
pub mod links;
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

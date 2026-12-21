//! Source text, locations and project-relative paths.

mod document;
mod line_index;
mod path;
mod span;

pub use document::SourceDocument;
pub use line_index::{LineCol, LineIndex};
pub use path::{PathError, RelPath};
pub use span::{Span, Spanned};

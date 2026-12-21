//! MG1xx: structure of the ADR.

pub(crate) mod chosen_option_not_first;
pub(crate) mod empty_section;
pub(crate) mod heading_level;
pub(crate) mod misplaced_subsection;
pub(crate) mod missing_chosen_option;
pub(crate) mod missing_considered_options;
pub(crate) mod missing_context;
pub(crate) mod missing_decision_outcome;
pub(crate) mod missing_justification;
pub(crate) mod missing_title;
pub(crate) mod multiple_titles;
pub(crate) mod section_order;
pub(crate) mod title_not_first;
pub(crate) mod yadr_missing_element;
pub(crate) mod yadr_syntax;
pub(crate) mod yadr_unknown_key;
pub(crate) mod yadr_value_type;

use crate::rules::DocumentContext;
use crate::source::Span;

/// Where to report a missing element: at the title if there is one,
/// otherwise at the start of the body.
pub(super) fn missing_element_span(ctx: &DocumentContext<'_>) -> Span {
    ctx.adr()
        .title
        .as_ref()
        .map_or_else(|| ctx.start_span(), |t| t.span)
}

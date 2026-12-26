//! Conversion of findings and fixes to protocol types.

use std::collections::HashMap;

use lsp_types::{
    CodeAction, CodeActionKind, CodeDescription, Diagnostic, DiagnosticRelatedInformation,
    DiagnosticSeverity, DocumentChanges, NumberOrString, OneOf,
    OptionalVersionedTextDocumentIdentifier, Range, TextDocumentEdit, TextEdit, Uri, WorkspaceEdit,
};
use madrguard_core::diagnostics::{Location, select_edits};
use madrguard_core::output::{RULES_DOCUMENTATION_URI, TOOL_NAME};
use madrguard_core::{Fix, RelPath, Severity};

use crate::position::{Encoding, PositionMap};

/// Kind of the action that applies all fixes of a document. Editors can run
/// it when saving.
pub const FIX_ALL: CodeActionKind = CodeActionKind::new("source.fixAll.madrguard");

/// What the client can process.
#[derive(Debug, Clone, Copy)]
pub struct ClientFeatures {
    /// Unit of columns.
    pub encoding: Encoding,
    /// Diagnostics may refer to other locations.
    pub related_information: bool,
    /// Diagnostics may link to a description of their code.
    pub code_description: bool,
    /// Edits may state the document version they were computed for.
    pub document_changes: bool,
    /// Code actions may be returned as such, not only as commands.
    pub code_actions: bool,
    /// Files can be watched on request.
    pub watch_files: bool,
    /// The client reports changed workspace folders.
    pub workspace_folders: bool,
}

/// A finding in an open document.
#[derive(Debug, Clone)]
pub struct Finding {
    /// The finding as shown in the editor.
    pub diagnostic: Diagnostic,
    /// The fix, if there is one.
    pub fix: Option<Fix>,
}

/// Converts a finding. `text` is the document's text, `locate` returns the
/// URI and, if known, the text of a project file.
pub fn finding<'a>(
    found: madrguard_core::Diagnostic,
    positions: &PositionMap<'_>,
    features: ClientFeatures,
    locate: impl Fn(&RelPath) -> Option<(Uri, Option<&'a str>)>,
) -> Finding {
    let mut message = found.message;
    for detail in [&found.explanation, &found.help].into_iter().flatten() {
        message.push_str("\n\n");
        message.push_str(detail);
    }
    let related: Vec<_> = found
        .related
        .iter()
        .filter(|_| features.related_information)
        .filter_map(|related| {
            let (uri, text) = locate(&related.location.path)?;
            let range = text.map_or_else(Range::default, |text| {
                range(
                    &related.location,
                    &PositionMap::new(text, features.encoding),
                )
            });
            Some(DiagnosticRelatedInformation {
                location: lsp_types::Location { uri, range },
                message: related.message.clone(),
            })
        })
        .collect();
    let description = format!(
        "{RULES_DOCUMENTATION_URI}#{}-{}",
        found.rule_id.to_ascii_lowercase(),
        found.rule_name
    );
    Finding {
        diagnostic: Diagnostic {
            range: range(&found.location, positions),
            severity: Some(severity(found.severity)),
            code: Some(NumberOrString::String(found.rule_id)),
            code_description: description
                .parse()
                .ok()
                .filter(|_| features.code_description)
                .map(|href| CodeDescription { href }),
            source: Some(TOOL_NAME.to_owned()),
            message,
            related_information: (!related.is_empty()).then_some(related),
            ..Diagnostic::default()
        },
        fix: found.fix,
    }
}

fn range(location: &Location, positions: &PositionMap<'_>) -> Range {
    location
        .span
        .map_or_else(|| positions.first_line(), |span| positions.range(span))
}

fn severity(severity: Severity) -> DiagnosticSeverity {
    match severity {
        Severity::Error => DiagnosticSeverity::ERROR,
        Severity::Warning => DiagnosticSeverity::WARNING,
        Severity::Info => DiagnosticSeverity::INFORMATION,
    }
}

/// An open document as code actions see it.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub uri: &'a Uri,
    pub version: i32,
    pub text: &'a str,
    pub findings: &'a [Finding],
}

/// The code actions for `selection`. `only` restricts the kinds; a kind
/// includes its sub-kinds, so `source.fixAll` asks for [`FIX_ALL`].
pub fn code_actions(
    target: Target<'_>,
    selection: Range,
    only: Option<&[CodeActionKind]>,
    features: ClientFeatures,
) -> Vec<CodeAction> {
    let wanted = |kind: &CodeActionKind| {
        only.is_none_or(|only| {
            only.iter().any(|requested| {
                kind.as_str()
                    .strip_prefix(requested.as_str())
                    .is_some_and(|rest| {
                        rest.is_empty() || rest.starts_with('.') || requested.as_str().is_empty()
                    })
            })
        })
    };
    let positions = PositionMap::new(target.text, features.encoding);
    let edit = |fixes: &[&Fix]| {
        let edits: Vec<TextEdit> = select_edits(target.text, fixes.iter().copied())
            .edits
            .into_iter()
            .map(|e| TextEdit::new(positions.range(e.span), e.replacement.clone()))
            .collect();
        (!edits.is_empty()).then(|| workspace_edit(target, edits, features))
    };

    let mut actions = Vec::new();
    if wanted(&CodeActionKind::QUICKFIX) {
        for finding in target.findings {
            let Some(fix) = &finding.fix else { continue };
            if !touches(finding.diagnostic.range, selection) {
                continue;
            }
            let Some(edit) = edit(&[fix]) else { continue };
            actions.push(CodeAction {
                title: fix.description.clone(),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![finding.diagnostic.clone()]),
                edit: Some(edit),
                is_preferred: Some(true),
                ..CodeAction::default()
            });
        }
    }
    // When no kind is requested, the action is only offered next to a fix.
    if wanted(&FIX_ALL) && (only.is_some() || !actions.is_empty()) {
        let fixes: Vec<&Fix> = target
            .findings
            .iter()
            .filter_map(|f| f.fix.as_ref())
            .collect();
        if let Some(edit) = edit(&fixes) {
            actions.push(CodeAction {
                title: "Fix all madrguard findings that can be fixed automatically".to_owned(),
                kind: Some(FIX_ALL),
                edit: Some(edit),
                ..CodeAction::default()
            });
        }
    }
    actions
}

fn touches(a: Range, b: Range) -> bool {
    a.start <= b.end && b.start <= a.end
}

// The key type is prescribed by the protocol types; URIs are not mutated.
#[allow(clippy::mutable_key_type)]
fn workspace_edit(
    target: Target<'_>,
    edits: Vec<TextEdit>,
    features: ClientFeatures,
) -> WorkspaceEdit {
    if features.document_changes {
        WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier {
                    uri: target.uri.clone(),
                    version: Some(target.version),
                },
                edits: edits.into_iter().map(OneOf::Left).collect(),
            }])),
            ..WorkspaceEdit::default()
        }
    } else {
        WorkspaceEdit::new(HashMap::from([(target.uri.clone(), edits)]))
    }
}

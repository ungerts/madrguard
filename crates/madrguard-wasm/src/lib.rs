//! # madrguard-wasm
//!
//! WebAssembly bindings for madrguard. The functions accept documents,
//! configuration and project knowledge as plain JavaScript values and return
//! plain JavaScript values shaped like the CLI's JSON output. Nothing here
//! touches a file system or the network: callers that want external link
//! checks perform them themselves and pass the outcomes in.
//!
//! The logic lives in [`api`] as ordinary Rust so it can be tested on any
//! host; this module only converts values.

pub mod api;

use std::collections::BTreeMap;

use madrguard_core::output::AdrOutput;
use madrguard_core::{Fix, ResourceOutcome};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;

use api::{ConfigInput, WorkspaceInput};

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** madrguard.toml as TOML text, or an object with the same structure. */
export type Config = string | Record<string, unknown>;

/** A document in memory. `path` is project-relative with `/` separators. */
export interface DocumentInput { path: string; text: string; }

/** A virtual project. Unknown paths are reported as skipped checks. */
export interface WorkspaceInput {
  config?: Config;
  targets: DocumentInput[];
  supporting?: DocumentInput[];
  files?: string[];
  directories?: string[];
  missing?: string[];
  listed?: string[];
  /** The current date (`YYYY-MM-DD`), needed to report due reviews. */
  today?: string;
}

/** What the engine needs to know before `checkWorkspace`. */
export interface Requirements {
  paths: string[];
  documents: string[];
  directories: string[];
  urls: string[];
}

export type ResourceOutcome =
  | { outcome: "valid" }
  | { outcome: "invalid"; reason: string }
  | { outcome: "unreachable"; reason: string }
  | { outcome: "rate-limited" }
  | { outcome: "permission-denied"; status: number }
  | { outcome: "timeout" }
  | { outcome: "not-checked"; reason: string };

/** Outcomes of external link checks, keyed by URL. */
export type ResourceResults = Record<string, ResourceOutcome>;

export type Severity = "error" | "warning" | "info";

/** Byte offsets into the UTF-8 encoding of the document. */
export interface Span { start: number; end: number; }

/** 1-based line; 1-based column counted in Unicode scalar values. */
export interface LineCol { line: number; column: number; }

export interface Location { path: string; span?: Span; start?: LineCol; end?: LineCol; }

export interface TextEdit { span: Span; replacement: string; }

export interface Fix { description: string; edits: TextEdit[]; }

export interface Diagnostic {
  rule_id: string;
  rule_name: string;
  severity: Severity;
  message: string;
  location: Location;
  related?: { location: Location; message: string }[];
  explanation?: string;
  help?: string;
  fix?: Fix;
}

export interface SkippedCheck { rule_id: string; rule_name: string; location: Location; reason: string; }

export interface OperationalFailure { path?: string; message: string; }

/** The same structure as `madrguard check --format json`. */
export interface Report {
  schema_version: number;
  tool: { name: string; version: string };
  summary: {
    errors: number;
    warnings: number;
    infos: number;
    fixable: number;
    skipped: number;
    failures: number;
    fixes_applied: number;
    fail_on: Severity;
  };
  diagnostics: Diagnostic[];
  skipped: SkippedCheck[];
  failures: OperationalFailure[];
  documents_checked: number;
}

export interface FixResult { text: string; applied: number; skipped: number; }

/**
 * A SARIF 2.1.0 log with one run, as `madrguard check --format sarif`
 * produces it, but without `originalUriBaseIds`: artifact URIs are relative
 * to `%SRCROOT%`, the project root.
 */
export type SarifLog = Record<string, unknown> & { version: "2.1.0"; runs: Record<string, unknown>[] };

/**
 * An issue of a GitLab Code Quality report, as `madrguard check --format
 * gitlab` produces it. `path` is relative to the project root, which must be
 * the repository root for GitLab to find the file.
 */
export interface GitlabIssue {
  description: string;
  check_name: string;
  fingerprint: string;
  severity: "info" | "minor" | "major";
  location: { path: string; lines: { begin: number } };
}

/** A value and where it was found. */
export interface Spanned { value: string; span: Span; }

export type Valence = "positive" | "neutral" | "negative" | "unspecified";

export interface Argument { kind: Valence; text: Spanned; }

export interface AdrOption {
  title: Spanned;
  description: Spanned | null;
  /** Pros, cons and neutral arguments. */
  arguments: Argument[];
}

export type Reference = {
  target:
    | { kind: "adr"; path: string }
    | { kind: "local"; path: string }
    | { kind: "external"; url: string };
  span: Span;
};

/**
 * The content of an ADR, independent of its format. Absent elements are
 * `null` or empty. Texts of Markdown ADRs are plain text; texts of YAML ADRs
 * are Markdown as written.
 */
export interface Adr {
  format: "madr" | "yadr";
  id: { number: number; digits: string } | null;
  title: Spanned | null;
  metadata: {
    status: Spanned | null;
    date: Spanned | null;
    review_date: Spanned | null;
    last_reviewed: Spanned | null;
    decision_makers: Spanned[];
    consulted: Spanned[];
    informed: Spanned[];
    decision_type: Spanned | null;
    tags: Spanned[];
  };
  context: Spanned | null;
  decision_drivers: Spanned[];
  considered_options: { span: Span; options: AdrOption[] } | null;
  /** Options with pros and cons that are not among the considered options. */
  unlisted_options: AdrOption[];
  outcome: {
    span: Span;
    text: string;
    chosen: { title: Spanned; statement: Spanned; justification: Spanned | null } | null;
    consequences: Argument[];
    confirmation: Spanned | null;
  } | null;
  more_information: Spanned | null;
  references: Reference[];
}

export interface ParsedAdr {
  /** False if the document could not be read, for example for invalid YAML. */
  complete: boolean;
  /** Index of the chosen option in `adr.considered_options.options`. */
  chosen_option: number | null;
  adr: Adr;
}

/** The same structure as `madrguard rules --format json`. */
export type RuleInfo = Record<string, unknown> & { id: string; name: string };
"#;

fn from_js<T: DeserializeOwned>(value: JsValue, what: &str) -> Result<T, JsError> {
    serde_wasm_bindgen::from_value(value).map_err(|e| JsError::new(&format!("invalid {what}: {e}")))
}

fn optional<T: DeserializeOwned>(value: Option<JsValue>, what: &str) -> Result<Option<T>, JsError> {
    match value {
        Some(value) if !value.is_undefined() && !value.is_null() => from_js(value, what).map(Some),
        _ => Ok(None),
    }
}

fn to_js<T: Serialize + ?Sized>(value: &T) -> Result<JsValue, JsError> {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| JsError::new(&format!("cannot convert the result: {e}")))
}

fn api_error(error: api::Error) -> JsError {
    JsError::new(error.message())
}

/// The madrguard version.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    madrguard_core::output::TOOL_VERSION.to_owned()
}

/// Metadata of all rules.
///
/// # Errors
///
/// Fails only if the result cannot be converted.
#[wasm_bindgen(unchecked_return_type = "RuleInfo[]")]
pub fn rules() -> Result<JsValue, JsError> {
    to_js(&madrguard_core::output::rule_entries())
}

/// Checks one document without project knowledge; checks that need it are
/// reported as skipped.
///
/// # Errors
///
/// Throws for an invalid path or configuration.
#[wasm_bindgen(js_name = checkDocument, unchecked_return_type = "Report")]
pub fn check_document(
    path: &str,
    text: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "Config")] config: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let config: Option<ConfigInput> = optional(config, "configuration")?;
    let result = api::check_document(path, text, config).map_err(api_error)?;
    to_js(&result.output())
}

/// Like `checkDocument`, but returns the report as a SARIF 2.1.0 log.
///
/// # Errors
///
/// Throws for an invalid path or configuration.
#[wasm_bindgen(js_name = checkDocumentSarif, unchecked_return_type = "SarifLog")]
pub fn check_document_sarif(
    path: &str,
    text: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "Config")] config: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let config: Option<ConfigInput> = optional(config, "configuration")?;
    let result = api::check_document(path, text, config).map_err(api_error)?;
    to_js(&result.sarif())
}

/// Like `checkDocument`, but returns the report as a GitLab Code Quality
/// report. Skipped checks and failures are not part of that format.
///
/// # Errors
///
/// Throws for an invalid path or configuration.
#[wasm_bindgen(js_name = checkDocumentGitlab, unchecked_return_type = "GitlabIssue[]")]
pub fn check_document_gitlab(
    path: &str,
    text: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "Config")] config: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let config: Option<ConfigInput> = optional(config, "configuration")?;
    let result = api::check_document(path, text, config).map_err(api_error)?;
    to_js(&result.gitlab())
}

/// Parses one document and returns its content (title, status, options with
/// pros and cons, outcome, ...) for display. No rules run.
///
/// # Errors
///
/// Throws for an invalid path or configuration, and for a file type that is
/// unsupported or not enabled in `files.formats`.
#[wasm_bindgen(js_name = parseDocument, unchecked_return_type = "ParsedAdr")]
pub fn parse_document(
    path: &str,
    text: &str,
    #[wasm_bindgen(unchecked_optional_param_type = "Config")] config: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let config: Option<ConfigInput> = optional(config, "configuration")?;
    let parsed = api::parse_document(path, text, config).map_err(api_error)?;
    to_js(&AdrOutput::new(&parsed))
}

/// What the engine needs to know about the project (unknown paths, document
/// contents, directory listings, external URLs) before `checkWorkspace`.
///
/// # Errors
///
/// Throws for invalid input or configuration.
#[wasm_bindgen(unchecked_return_type = "Requirements")]
pub fn requirements(
    #[wasm_bindgen(unchecked_param_type = "WorkspaceInput")] input: JsValue,
) -> Result<JsValue, JsError> {
    let input: WorkspaceInput = from_js(input, "workspace input")?;
    to_js(&api::requirements(input).map_err(api_error)?)
}

/// Checks a virtual project. Pass `resources` to report the outcomes of
/// external link checks; without it, external links are not judged.
///
/// # Errors
///
/// Throws for invalid input or configuration.
#[wasm_bindgen(js_name = checkWorkspace, unchecked_return_type = "Report")]
pub fn check_workspace(
    #[wasm_bindgen(unchecked_param_type = "WorkspaceInput")] input: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "ResourceResults")] resources: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let input: WorkspaceInput = from_js(input, "workspace input")?;
    let resources: Option<BTreeMap<String, ResourceOutcome>> =
        optional(resources, "resource results")?;
    let result = api::check_workspace(input, resources).map_err(api_error)?;
    to_js(&result.output())
}

/// Like `checkWorkspace`, but returns the report as a SARIF 2.1.0 log.
///
/// # Errors
///
/// Throws for invalid input or configuration.
#[wasm_bindgen(js_name = checkWorkspaceSarif, unchecked_return_type = "SarifLog")]
pub fn check_workspace_sarif(
    #[wasm_bindgen(unchecked_param_type = "WorkspaceInput")] input: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "ResourceResults")] resources: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let input: WorkspaceInput = from_js(input, "workspace input")?;
    let resources: Option<BTreeMap<String, ResourceOutcome>> =
        optional(resources, "resource results")?;
    let result = api::check_workspace(input, resources).map_err(api_error)?;
    to_js(&result.sarif())
}

/// Like `checkWorkspace`, but returns the report as a GitLab Code Quality
/// report. Skipped checks and failures are not part of that format.
///
/// # Errors
///
/// Throws for invalid input or configuration.
#[wasm_bindgen(js_name = checkWorkspaceGitlab, unchecked_return_type = "GitlabIssue[]")]
pub fn check_workspace_gitlab(
    #[wasm_bindgen(unchecked_param_type = "WorkspaceInput")] input: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "ResourceResults")] resources: Option<JsValue>,
) -> Result<JsValue, JsError> {
    let input: WorkspaceInput = from_js(input, "workspace input")?;
    let resources: Option<BTreeMap<String, ResourceOutcome>> =
        optional(resources, "resource results")?;
    let result = api::check_workspace(input, resources).map_err(api_error)?;
    to_js(&result.gitlab())
}

/// Applies fixes taken from diagnostics of a report on `text`. Fixes that
/// overlap an applied fix are skipped; check again afterwards.
///
/// # Errors
///
/// Throws if `fixes` is not an array of fixes.
#[wasm_bindgen(js_name = applyFixes, unchecked_return_type = "FixResult")]
pub fn apply_fixes(
    text: &str,
    #[wasm_bindgen(unchecked_param_type = "Fix[]")] fixes: JsValue,
) -> Result<JsValue, JsError> {
    let fixes: Vec<Fix> = from_js(fixes, "fixes")?;
    to_js(&api::apply_fixes(text, &fixes))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{AdrOutput, api};

    /// `madrguard-core` compares the metadata of the model with the known fields.
    #[test]
    fn typescript_has_the_metadata_of_the_model() {
        let parsed = api::parse_document("0001-x.md", "# T\n", None).expect("parsed");
        let output = serde_json::to_value(AdrOutput::new(&parsed)).expect("JSON");
        let metadata = output["adr"]["metadata"].as_object().expect("object");
        let expected: BTreeMap<_, _> = metadata
            .iter()
            .map(|(name, value)| {
                let is_list = value.is_array();
                let kind = if is_list {
                    "Spanned[]"
                } else {
                    "Spanned | null"
                };
                (name.as_str(), kind)
            })
            .collect();

        // `wasm_bindgen` removes the constant with the types from the program.
        let declared: BTreeMap<_, _> = include_str!("lib.rs")
            .lines()
            .skip_while(|line| *line != "  metadata: {")
            .skip(1)
            .take_while(|line| *line != "  };")
            .map(|line| line.trim().trim_end_matches(';'))
            .map(|line| line.split_once(": ").expect("name and type"))
            .collect();
        assert_eq!(declared, expected);
    }
}

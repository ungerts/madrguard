//! Runtime tests in a WebAssembly engine (Node.js), through the exported
//! JavaScript-facing functions: `wasm-pack test --node crates/madrguard-wasm`.

#![cfg(target_arch = "wasm32")]

use madrguard_wasm::{
    apply_fixes, check_document, check_document_gitlab, check_document_sarif, check_workspace,
    check_workspace_gitlab, check_workspace_sarif, parse_document, requirements, rules, version,
};
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen_test::wasm_bindgen_test;

const INCOMPLETE: &str =
    "# Use PostgreSQL\n\n## Context and Problem Statement\n\nWhich database?\n";

fn js(value: &Value) -> JsValue {
    serde::Serialize::serialize(value, &serde_wasm_bindgen::Serializer::json_compatible())
        .expect("convertible")
}

fn rust(value: JsValue) -> Value {
    serde_wasm_bindgen::from_value(value).expect("plain JSON value")
}

fn rule_ids(report: &Value) -> Vec<&str> {
    report["diagnostics"]
        .as_array()
        .expect("array")
        .iter()
        .map(|d| d["rule_id"].as_str().expect("string"))
        .collect()
}

#[wasm_bindgen_test]
fn reports_version_and_rules() {
    assert_eq!(version(), env!("CARGO_PKG_VERSION"));
    let rules = rust(rules().expect("ok"));
    let first = &rules.as_array().expect("array")[0];
    assert!(first["id"].as_str().expect("id").starts_with("MG"));
    assert!(first["scope"].is_string());
}

#[wasm_bindgen_test]
fn checks_a_document() {
    let report = rust(
        check_document("docs/decisions/0001-use-postgresql.md", INCOMPLETE, None).expect("ok"),
    );
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["tool"]["name"], "madrguard");
    assert_eq!(rule_ids(&report), ["MG103", "MG104"]);
    assert_eq!(report["summary"]["fail_on"], "warning");
    assert_eq!(report["documents_checked"], 1);
}

#[wasm_bindgen_test]
fn parses_a_document() {
    let parsed = rust(parse_document("docs/decisions/0001-x.md", INCOMPLETE, None).expect("ok"));
    assert_eq!(parsed["adr"]["title"]["value"], "Use PostgreSQL");
    assert_eq!(parsed["adr"]["context"]["value"], "Which database?");
    assert!(parsed["adr"]["outcome"].is_null());
    assert!(parsed["chosen_option"].is_null());
    assert!(parse_document("a.txt", "", None).is_err());
}

#[wasm_bindgen_test]
fn accepts_toml_and_object_configuration() {
    let toml = JsValue::from_str("[lint]\nignore = [\"MG103\"]\n");
    let object = js(&json!({ "lint": { "ignore": ["MG103"], "fail_on": "error" } }));
    let from_toml =
        rust(check_document("docs/decisions/0001-x.md", INCOMPLETE, Some(toml)).expect("ok"));
    let from_object =
        rust(check_document("docs/decisions/0001-x.md", INCOMPLETE, Some(object)).expect("ok"));
    assert_eq!(rule_ids(&from_toml), ["MG104"]);
    assert_eq!(rule_ids(&from_object), ["MG104"]);
    assert_eq!(from_object["summary"]["fail_on"], "error");
}

#[wasm_bindgen_test]
fn throws_errors_instead_of_panicking() {
    assert!(check_document("a.md", "", Some(JsValue::from_str("[lint"))).is_err());
    assert!(check_document("a.md", "", Some(js(&json!({ "lnt": {} })))).is_err());
    assert!(check_document("../a.md", "", None).is_err());
    assert!(requirements(js(&json!({ "targets": 3 }))).is_err());
    assert!(apply_fixes("", js(&json!({ "not": "an array" }))).is_err());
}

#[wasm_bindgen_test]
fn runs_the_two_step_workspace_flow() {
    let text = "# Use X\n\n## Context and Problem Statement\n\nSee [y](0002-y.md) and <https://example.com/gone>.\n";
    let mut input = json!({
        "config": "[links]\nnetwork = true\n",
        "targets": [{ "path": "docs/decisions/0001-use-x.md", "text": text }],
    });

    let needed = rust(requirements(js(&input)).expect("ok"));
    assert_eq!(needed["paths"], json!(["docs/decisions/0002-y.md"]));
    assert_eq!(needed["urls"], json!(["https://example.com/gone"]));

    let before = rust(check_workspace(js(&input), None).expect("ok"));

    input["missing"] = json!(["docs/decisions/0002-y.md"]);
    let resources = js(&json!({
        "https://example.com/gone": { "outcome": "invalid", "reason": "HTTP 404" }
    }));
    let after = rust(check_workspace(js(&input), Some(resources)).expect("ok"));

    assert_eq!(
        rule_ids(&after).len(),
        rule_ids(&before).len() + 2,
        "a missing local target and a confirmed broken URL"
    );
    assert!(
        after["skipped"].as_array().expect("array").len()
            < before["skipped"].as_array().expect("array").len()
    );
}

#[wasm_bindgen_test]
fn applies_fixes_with_non_ascii_text() {
    let text = "# Größe wählen\n\n## Context and Problem Statement\n\nWelche?   \n";
    let report = rust(check_document("docs/decisions/0001-x.md", text, None).expect("ok"));
    let fixes: Vec<Value> = report["diagnostics"]
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|d| d.get("fix").cloned())
        .collect();
    assert!(!fixes.is_empty());
    let result = rust(apply_fixes(text, js(&Value::Array(fixes.clone()))).expect("ok"));
    assert_eq!(result["applied"], fixes.len());
    let fixed = result["text"].as_str().expect("text");
    assert!(fixed.starts_with("# Größe wählen"));
    assert!(!fixed.contains("Welche?   "));
}

#[wasm_bindgen_test]
fn returns_gitlab_reports() {
    let path = "docs/decisions/0001-use-postgresql.md";
    let document = rust(check_document_gitlab(path, INCOMPLETE, None).expect("ok"));
    let names: Vec<&str> = document
        .as_array()
        .expect("array")
        .iter()
        .map(|i| i["check_name"].as_str().expect("name"))
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names[0].starts_with("MG103 ") && names[1].starts_with("MG104 "));
    assert_eq!(document[0]["location"]["path"], path);

    let input = js(&json!({ "targets": [{ "path": path, "text": INCOMPLETE }] }));
    let workspace = rust(check_workspace_gitlab(input, None).expect("ok"));
    assert_eq!(workspace[0], document[0]);
}

#[wasm_bindgen_test]
fn returns_sarif_logs() {
    let log = rust(
        check_document_sarif("docs/decisions/0001-use-postgresql.md", INCOMPLETE, None)
            .expect("ok"),
    );
    assert_eq!(log["version"], "2.1.0");
    let run = &log["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "madrguard");
    let ids: Vec<&str> = run["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(|r| r["ruleId"].as_str().expect("id"))
        .collect();
    assert_eq!(ids, ["MG103", "MG104"]);

    let input = js(&json!({
        "targets": [{ "path": "docs/decisions/0001-x.md", "text": INCOMPLETE }],
    }));
    let log = rust(check_workspace_sarif(input, None).expect("ok"));
    assert_eq!(
        log["runs"][0]["invocations"][0]["executionSuccessful"],
        true
    );
}

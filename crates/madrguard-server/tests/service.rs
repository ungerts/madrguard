//! Tests of the whole service in memory. Token issuers are local servers.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::encoding::AsDer;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeySize;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::routing::get;
use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use madrguard_server::{SPECIFICATION, ServerConfig, router};
use serde_json::{Value, json};
use tower::ServiceExt;

const DOCUMENT: &str = "# Use X\n\n## Context and Problem Statement\n\nWhich? See [docs](https://example.com/) and [other](0002-y.md).   \n";

// --- Responses, checked against the specification -------------------------

struct Response {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Response {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("JSON body")
    }

    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |v| v.to_str().expect("text"))
    }
}

fn specification() -> Value {
    serde_yaml_ng::from_str(SPECIFICATION).expect("valid YAML")
}

/// Follows a local reference.
fn resolve<'a>(root: &'a Value, value: &'a Value) -> &'a Value {
    match value.get("$ref").and_then(Value::as_str) {
        Some(reference) => root
            .pointer(reference.trim_start_matches('#'))
            .expect("reference"),
        None => value,
    }
}

fn validate(schema: &Value, value: &Value) {
    let mut schema = schema.clone();
    schema["components"] = specification()["components"].clone();
    let validator = jsonschema::draft202012::new(&schema).expect("valid schema");
    let errors: Vec<String> = validator
        .iter_errors(value)
        .map(|e| format!("{}: {e}", e.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}\n{value:#}");
}

/// Checks status, media type and body against the specification.
fn check_response(method: &str, path: &str, response: &Response) {
    assert!(!response.header("x-flow-id").is_empty());
    let spec = specification();
    let path = path.split('?').next().expect("path");
    let template = match path.strip_prefix("/rules/") {
        Some(_) => "/rules/{rule_id}",
        None => path,
    };
    let operation = &spec["paths"][template][method.to_lowercase()];
    if operation.is_null() {
        assert!(matches!(response.status.as_u16(), 404 | 405));
        validate(
            &json!({ "$ref": "#/components/schemas/Problem" }),
            &response.json(),
        );
        return;
    }
    let responses = &operation["responses"];
    let status = response.status.as_u16().to_string();
    let documented = responses
        .get(&status)
        .or_else(|| responses.get("default"))
        .unwrap_or_else(|| panic!("{method} {path}: status {status} is not documented"));
    let content = &resolve(&spec, documented)["content"];
    let media_type = response.header("content-type");
    let schema = &content[media_type]["schema"];
    assert!(!schema.is_null(), "{method} {path}: {media_type}");
    if media_type.contains("json") {
        validate(schema, &response.json());
    }
}

async fn send(app: &Router, request: Request<Body>) -> Response {
    let method = request.method().to_string();
    let path = request.uri().to_string();
    let response = app.clone().oneshot(request).await.expect("infallible");
    let (parts, body) = response.into_parts();
    let response = Response {
        status: parts.status,
        headers: parts.headers,
        body: to_bytes(body, usize::MAX).await.expect("body").to_vec(),
    };
    check_response(&method, &path, &response);
    response
}

fn post(path: &str, body: &Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

async fn fetch(app: &Router, path: &str) -> Response {
    send(
        app,
        Request::get(path).body(Body::empty()).expect("request"),
    )
    .await
}

fn config(toml: &str) -> ServerConfig {
    ServerConfig::load(toml, []).expect("valid configuration")
}

fn open_service() -> Router {
    router(&ServerConfig::default()).expect("router")
}

// --- Operations -----------------------------------------------------------

fn lint_request() -> Value {
    json!({
        "targets": [{ "path": "docs/decisions/0001-use-x.md", "text": DOCUMENT }],
        "files": ["docs/decisions/0002-y.md"],
    })
}

#[tokio::test]
async fn lint_report_has_the_shape_of_the_cli() {
    let app = open_service();
    let response = send(&app, post("/lint-reports", &lint_request())).await;
    assert_eq!(response.status, StatusCode::OK);
    let report = response.json();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["documents_checked"], 1);
    let ids: Vec<&str> = report["diagnostics"]
        .as_array()
        .expect("array")
        .iter()
        .map(|d| d["rule_id"].as_str().expect("id"))
        .collect();
    assert!(ids.contains(&"MG103") && ids.contains(&"MG104"), "{ids:?}");
    // Links are never opened, but this is not kept secret.
    let skipped = report["skipped"].to_string();
    assert!(
        skipped.contains("does not open external links"),
        "{skipped}"
    );
    // The date is known, although the request does not contain it.
    assert!(!skipped.contains("MG207"), "{skipped}");
}

#[tokio::test]
async fn checks_of_unreadable_documents_are_reported_as_skipped() {
    let request = json!({
        "targets": [{ "path": "adr/0001-x.yaml", "text": "title: [x\n" }],
        "config": {
            "files": { "formats": ["yadr"], "include": ["**/*.yaml"] },
            "lint": { "select": ["MG114", "MG115", "MG301", "MG305", "MG602"] },
        },
    });
    let response = send(&open_service(), post("/lint-reports", &request)).await;
    assert_eq!(response.status, StatusCode::OK);
    let report = response.json();
    assert_eq!(report["summary"]["errors"], 1);
    let skipped = report["skipped"].as_array().expect("array");
    let ids: Vec<_> = skipped.iter().map(|s| &s["rule_id"]).collect();
    assert_eq!(ids, ["MG115", "MG301", "MG305", "MG602"]);
}

#[tokio::test]
async fn unknown_directory_listings_are_reported_as_skipped() {
    let app = open_service();
    let listing_skips = |report: Value| -> Vec<Value> {
        let skipped = report["skipped"].as_array().expect("array").clone();
        let listing = |s: &Value| s["location"]["path"] == "docs/decisions";
        skipped.into_iter().filter(listing).collect()
    };
    let mut request = lint_request();
    let response = send(&app, post("/lint-reports", &request)).await;
    assert_eq!(response.status, StatusCode::OK);
    let skipped = listing_skips(response.json());
    let ids: Vec<_> = skipped.iter().map(|s| &s["rule_id"]).collect();
    assert_eq!(ids, ["MG503", "MG504", "MG505"]);
    assert_eq!(
        skipped[0]["reason"],
        "the complete listing of directory `docs/decisions` is unknown"
    );

    request["listed"] = json!(["docs/decisions"]);
    let response = send(&app, post("/lint-reports", &request)).await;
    assert_eq!(listing_skips(response.json()), Vec::<Value>::new());
}

#[tokio::test]
async fn lint_report_is_available_as_sarif() {
    let app = open_service();
    let request = |accept: &str| {
        let mut request = post("/lint-reports", &lint_request());
        request
            .headers_mut()
            .insert("accept", accept.parse().expect("header"));
        request
    };
    let response = send(&app, request("application/sarif+json")).await;
    assert_eq!(response.header("content-type"), "application/sarif+json");
    assert!(response.header("vary").contains("accept"));
    let runs = response.json()["runs"].clone();
    assert!(!runs[0]["results"].as_array().expect("array").is_empty());

    let response = send(&app, request("text/html")).await;
    assert_eq!(response.status, StatusCode::NOT_ACCEPTABLE);
}

#[tokio::test]
async fn configuration_is_accepted_as_text_and_object() {
    let app = open_service();
    for config in [
        json!("[lint]\nselect = [\"MG104\"]\nfail_on = \"error\"\n"),
        json!({ "lint": { "select": ["MG104"], "fail_on": "error" } }),
    ] {
        let mut request = lint_request();
        request["config"] = config;
        let report = send(&app, post("/lint-reports", &request)).await.json();
        assert_eq!(report["summary"]["errors"], 1, "{report:#}");
        assert_eq!(report["summary"]["fail_on"], "error");
    }
}

#[tokio::test]
async fn parsed_and_fixed_documents() {
    let app = open_service();
    let text = "---\nstatus: accepted\ntags: [a]\n---\n\n# Use X\n\n## Considered Options\n\n* X\n* Y\n\n## Decision Outcome\n\nChosen option: \"X\", because [fast](https://example.com/).\n\n### Consequences\n\n* Good, because x\n\n## Pros and Cons of the Options\n\n### X\n\n* Bad, because y\n";
    let request = json!({ "path": "adr/0001-use-x.md", "text": text });
    let parsed = send(&app, post("/parsed-documents", &request)).await.json();
    assert_eq!(parsed["chosen_option"], 0);
    assert_eq!(parsed["adr"]["metadata"]["status"]["value"], "accepted");

    let report = send(&app, post("/lint-reports", &lint_request()))
        .await
        .json();
    let fixes: Vec<Value> = report["diagnostics"]
        .as_array()
        .expect("array")
        .iter()
        .filter_map(|d| d.get("fix").cloned())
        .collect();
    assert!(!fixes.is_empty());
    let request = json!({ "text": DOCUMENT, "fixes": fixes });
    let fixed = send(&app, post("/fixed-documents", &request)).await.json();
    assert_eq!(fixed["applied"], fixes.len());
    assert_ne!(fixed["text"], DOCUMENT);
}

/// `madrguard-core` compares the metadata of the model with the known fields.
#[tokio::test]
async fn specification_has_the_metadata_of_the_model() {
    let request = json!({ "path": "0001-x.md", "text": "# T\n" });
    let response = send(&open_service(), post("/parsed-documents", &request)).await;
    let parsed = response.json();
    let metadata = parsed["adr"]["metadata"].as_object().expect("object");
    let expected: serde_json::Map<_, _> = metadata
        .iter()
        .map(|(name, value)| {
            let is_list = value.is_array();
            let schema = if is_list { "Texts" } else { "OptionalText" };
            let reference = format!("#/components/schemas/{schema}");
            (name.clone(), json!({ "$ref": reference }))
        })
        .collect();
    let specified = &specification()["components"]["schemas"]["Adr"]["properties"]["metadata"];
    assert_eq!(specified["properties"], Value::Object(expected));

    let lists = metadata.iter().filter(|(_, value)| value.is_array());
    let lists: BTreeSet<_> = lists.map(|(name, _)| name.as_str()).collect();
    let required = specified["required"].as_array().expect("array");
    let required: BTreeSet<_> = required.iter().filter_map(Value::as_str).collect();
    assert_eq!(required, lists);
}

#[tokio::test]
async fn invalid_requests_are_problems() {
    let app = open_service();
    let document = json!({ "path": "0001-x.md", "text": "" });
    let edit = json!({ "span": { "start": 2, "end": 1 }, "replacement": "" });
    let fix = json!({ "description": "", "edits": [edit] });
    for (path, body, expected) in [
        ("/lint-reports", json!({}), "`targets`"),
        ("/lint-reports", json!([]), ""),
        ("/lint-reports", json!({ "target": [document] }), "target"),
        (
            "/lint-reports",
            json!({ "targets": [{ "path": "../x.md", "text": "" }] }),
            "escapes",
        ),
        (
            "/lint-reports",
            json!({ "targets": [document], "config": { "lint": { "select": ["NOPE"] } } }),
            "NOPE",
        ),
        (
            "/parsed-documents",
            json!({ "path": "x.yaml", "text": "" }),
            "files.formats",
        ),
        (
            "/fixed-documents",
            json!({ "text": "abc", "fixes": [fix] }),
            "span",
        ),
        (
            "/fixed-documents",
            json!({ "text": "", "fixes": vec![json!({ "description": "", "edits": [] }); 10_001] }),
            "10000",
        ),
    ] {
        let response = send(&app, post(path, &body)).await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{path} {expected}"
        );
        let problem = response.json();
        assert_eq!(problem["status"], 400);
        let detail = problem["detail"].as_str().expect("detail");
        assert!(detail.contains(expected), "{detail}");
    }

    let malformed = Request::post("/lint-reports")
        .header("content-type", "application/json")
        .body(Body::from("{"));
    let response = send(&app, malformed.expect("request")).await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);

    let text = Request::post("/lint-reports").body(Body::from("{}"));
    let response = send(&app, text.expect("request")).await;
    assert_eq!(response.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let large = json!({ "path": "0001-x.md", "text": "x".repeat(1024 * 1024) });
    let response = send(&app, post("/parsed-documents", &large)).await;
    assert_eq!(response.status, StatusCode::PAYLOAD_TOO_LARGE);

    assert_eq!(fetch(&app, "/nothing").await.status, StatusCode::NOT_FOUND);
    let response = fetch(&app, "/lint-reports").await;
    assert_eq!(response.status, StatusCode::METHOD_NOT_ALLOWED);
}

/// A policy for one field per pattern.
fn policy(patterns: &[String]) -> Value {
    let field = |(i, pattern)| json!({ "name": format!("f{i}"), "pattern": pattern });
    let fields: Vec<Value> = patterns.iter().enumerate().map(field).collect();
    json!({ "metadata": { "fields": fields } })
}

fn globs(length: usize) -> Value {
    // The default of `files.include` counts as well.
    json!({ "files": { "include": ["a"] }, "organization": { "ignore": ["a".repeat(length - 1)] } })
}

/// The configuration as an object and as TOML text.
fn both_forms(config: &Value) -> [Value; 2] {
    [
        config.clone(),
        toml::to_string(config).expect("serializable").into(),
    ]
}

async fn parse_with(app: &Router, config: &Value) -> Response {
    let body = json!({ "path": "0001-x.md", "text": "# X\n", "config": config });
    send(app, post("/parsed-documents", &body)).await
}

async fn lint_with(app: &Router, config: &Value) -> Response {
    let mut body = lint_request();
    body["config"] = config.clone();
    send(app, post("/lint-reports", &body)).await
}

#[track_caller]
fn assert_rejected(response: &Response, setting: &str, limit: &str) {
    assert_eq!(response.status, StatusCode::BAD_REQUEST, "{limit}");
    let problem = response.json();
    let detail = problem["detail"].as_str().expect("detail");
    assert!(detail.contains(setting), "{detail}");
    assert!(detail.contains(limit), "{detail}");
}

const PATTERN: &str = "`metadata.fields.pattern`";

#[tokio::test]
async fn number_and_length_of_patterns_and_globs_are_limited() {
    let app = open_service();
    let (short, long) = ("a".to_owned(), "a".repeat(32 * 1024));
    for (accepted, rejected, setting, limit) in [
        (
            policy(&vec![short.clone(); 256]),
            policy(&vec![short.clone(); 257]),
            PATTERN,
            "more than 256 patterns",
        ),
        (
            policy(std::slice::from_ref(&long)),
            policy(&[long.clone(), short]),
            PATTERN,
            "longer than 32768 bytes",
        ),
        (
            globs(64 * 1024),
            globs(64 * 1024 + 1),
            "`organization.ignore`",
            "longer than 65536 bytes",
        ),
    ] {
        for config in both_forms(&accepted) {
            assert_eq!(lint_with(&app, &config).await.status, StatusCode::OK);
            assert_eq!(parse_with(&app, &config).await.status, StatusCode::OK);
        }
        for config in both_forms(&rejected) {
            assert_rejected(&lint_with(&app, &config).await, setting, limit);
            assert_rejected(&parse_with(&app, &config).await, setting, limit);
        }
    }
}

#[tokio::test]
async fn deeply_nested_globs_do_not_stop_the_service() {
    let app = open_service();
    let nested = |depth| format!("{}a{}", "{".repeat(depth), "}".repeat(depth));
    let limit = "more than 100 levels deep";
    for (section, key) in [
        ("files", "include"),
        ("files", "exclude"),
        ("organization", "ignore"),
    ] {
        let config = |depth| both_forms(&json!({ section: { key: [nested(depth)] } }));
        for config in config(100) {
            assert_eq!(lint_with(&app, &config).await.status, StatusCode::OK);
        }
        let setting = format!("`{section}.{key}`");
        for config in [config(101), config(30_000)].concat() {
            assert_rejected(&lint_with(&app, &config).await, &setting, limit);
            assert_rejected(&parse_with(&app, &config).await, &setting, limit);
        }
    }
    let field = json!({ "name": "x", "required_when": { "paths": [nested(30_000)] } });
    let setting = "`metadata.fields.required_when.paths`";
    for config in both_forms(&json!({ "metadata": { "fields": [field] } })) {
        assert_rejected(&lint_with(&app, &config).await, setting, limit);
    }
}

#[tokio::test]
async fn size_of_compiled_patterns_is_limited() {
    let app = open_service();
    // 8 MiB each.
    let config = |count| both_forms(&policy(&vec!["(?:[ab]{1000}){100}".to_owned(); count]));
    let [object, _] = config(4);
    assert_eq!(parse_with(&app, &object).await.status, StatusCode::OK);
    for config in config(5) {
        let response = parse_with(&app, &config).await;
        assert_rejected(&response, PATTERN, "more than 33554432 bytes");
    }
}

#[tokio::test]
async fn effort_of_comparing_with_patterns_is_limited() {
    let app = open_service();
    // 2 MiB. Comparing ends after 41 characters, but could take longer.
    let config = policy(&[r"\w{40}".to_owned()]);
    for (length, expected) in [(18_500, StatusCode::OK), (19_500, StatusCode::BAD_REQUEST)] {
        for config in both_forms(&config) {
            let text = format!("---\nf0: {}\n---\n\n# X\n", "a".repeat(length));
            let request = json!({
                "targets": [{ "path": "0001-x.md", "text": text }],
                "config": config,
            });
            let response = send(&app, post("/lint-reports", &request)).await;
            assert_eq!(response.status, expected, "{length}");
            if expected == StatusCode::BAD_REQUEST {
                assert_rejected(&response, PATTERN, "comparing the documents");
            }
        }
    }
}

#[tokio::test]
async fn ordinary_policies_are_far_from_the_limits() {
    let words: Vec<String> = (0..500).map(|i| format!("component{i}")).collect();
    let kinds = [
        "[A-Z]+-[0-9]+",
        r"\d{4}-\d{2}-\d{2}",
        r"https?://[^\s]+",
        r"\p{Lu}[\p{L} .'-]*",
        r"(?i)[a-z]+(, *[a-z]+)*",
    ];
    let mut patterns: Vec<String> = (0..20).flat_map(|_| kinds.map(str::to_owned)).collect();
    patterns.push(words.join("|"));
    let targets: Vec<Value> = (0..300)
        .map(|i| {
            json!({
                "path": format!("docs/decisions/{i:04}-x.md"),
                "text": "---\nf0: ARCH-12\nf3: Ada Lovelace\nf100: component7\n---\n\n# X\n",
            })
        })
        .collect();
    let request = json!({ "targets": targets, "config": policy(&patterns) });
    let response = send(&open_service(), post("/lint-reports", &request)).await;
    assert_eq!(response.status, StatusCode::OK);
}

#[tokio::test]
async fn hostile_documents_do_not_stop_the_service() {
    let app = open_service();
    let formats = json!({ "files": { "formats": ["madr", "yadr"], "include": ["**/*"] } });
    for (path, text) in [
        ("0001-x.yaml", "- ".repeat(400_000)),
        ("0001-x.yaml", "? ".repeat(400_000)),
        ("0001-x.yaml", format!("{{{}}}", "a: b, ".repeat(10_000))),
        (
            "0001-x.md",
            format!("---\n{}x\n---\n", "- ".repeat(400_000)),
        ),
        ("0001-x.md", "* ".repeat(50_000)),
        ("0001-x.md", "![a".repeat(50_000)),
    ] {
        let request = json!({ "targets": [{ "path": path, "text": text }], "config": formats });
        let response = send(&app, post("/lint-reports", &request)).await;
        assert_eq!(response.status, StatusCode::OK);
    }
    // Deeply nested JSON.
    let request = Request::post("/lint-reports")
        .header("content-type", "application/json")
        .body(Body::from(format!("{{\"config\":{}", "[".repeat(500_000))));
    let response = send(&app, request.expect("request")).await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn links_with_very_deep_paths_do_not_stop_the_service() {
    let app = open_service();
    let link = format!("[a]({}x.md)", "a/".repeat(200_000));
    let mut request = json!({
        "targets": [{ "path": "0001-x.md", "text": link }],
        "config": { "lint": { "select": ["MG301"] } },
    });
    let report = send(&app, post("/lint-reports", &request)).await.json();
    assert_eq!(report["skipped"].as_array().expect("array").len(), 1);
    request["listed"] = json!([""]);
    let report = send(&app, post("/lint-reports", &request)).await.json();
    assert_eq!(report["diagnostics"][0]["rule_id"], "MG301");
}

#[tokio::test]
async fn rules_are_paginated() {
    let app = router(&config(
        "[server]\npublic_url = \"https://x.example/adr/\"\n",
    ))
    .expect("ok");
    let mut path = "/rules?limit=7".to_owned();
    let mut ids = Vec::new();
    let mut previous = None;
    loop {
        let page = fetch(&app, &path).await.json();
        let url = |name: &str| page.get(name)?.as_str().map(str::to_owned);
        assert_eq!(url("prev"), previous);
        previous = url("self");
        for rule in page["items"].as_array().expect("items") {
            ids.push(rule["id"].as_str().expect("id").to_owned());
        }
        let Some(next) = url("next") else { break };
        path = next
            .strip_prefix("https://x.example/adr")
            .expect("public URL")
            .to_owned();
    }
    let expected: Vec<&str> = madrguard_core::output::rule_entries()
        .iter()
        .map(|r| r.meta.id)
        .collect();
    assert_eq!(ids, expected);

    for query in ["limit=0", "limit=101", "limit=x", "cursor=x", "offset=1"] {
        let response = fetch(&app, &format!("/rules?{query}")).await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{query}");
    }
}

#[tokio::test]
async fn single_rules_and_operations() {
    let app = open_service();
    let rule = fetch(&app, "/rules/MG101").await.json();
    assert_eq!(rule["name"], "missing-title");
    assert_eq!(
        fetch(&app, "/rules/MG999").await.status,
        StatusCode::NOT_FOUND
    );
    for path in ["/health/live", "/health/ready"] {
        assert_eq!(fetch(&app, path).await.json()["status"], "ok");
    }
    let response = fetch(&app, "/openapi.yaml").await;
    assert_eq!(response.body, SPECIFICATION.as_bytes());
}

#[tokio::test]
async fn flow_ids_and_compression() {
    let app = open_service();
    let request = |flow_id: &str| {
        Request::get("/health/live")
            .header("x-flow-id", flow_id)
            .body(Body::empty())
            .expect("request")
    };
    let response = send(&app, request("abc/DEF-1_=+")).await;
    assert_eq!(response.header("x-flow-id"), "abc/DEF-1_=+");
    for malformed in ["a b", "a\"b", &"a".repeat(129)] {
        let response = send(&app, request(malformed)).await;
        assert_eq!(response.header("x-flow-id").len(), 36);
    }

    let request = Request::get("/rules")
        .header("accept-encoding", "gzip")
        .body(Body::empty());
    let response = app
        .oneshot(request.expect("request"))
        .await
        .expect("infallible");
    assert_eq!(response.headers()["content-encoding"], "gzip");
}

#[tokio::test]
async fn slow_requests_end_and_excess_requests_are_rejected() {
    let app = router(&config(
        "[server]\nmax_concurrent_requests = 1\nrequest_timeout_seconds = 1\n",
    ))
    .expect("router");
    // A body that never arrives.
    let slow = Request::post("/lint-reports")
        .header("content-type", "application/json")
        .body(Body::from_stream(Pending));
    let slow = tokio::spawn({
        let app = app.clone();
        async move { send(&app, slow.expect("request")).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let rejected = send(&app, post("/lint-reports", &lint_request())).await;
    assert_eq!(rejected.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(rejected.header("retry-after"), "1");
    // Other operations are not affected.
    assert_eq!(fetch(&app, "/rules").await.status, StatusCode::OK);

    let slow = slow.await.expect("response");
    assert_eq!(slow.status, StatusCode::SERVICE_UNAVAILABLE);
    let accepted = send(&app, post("/lint-reports", &lint_request())).await;
    assert_eq!(accepted.status, StatusCode::OK);
}

/// A stream that never yields.
struct Pending;

impl futures_core::Stream for Pending {
    type Item = Result<Vec<u8>, std::io::Error>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Pending
    }
}

// --- Authentication -------------------------------------------------------

struct SigningKey {
    id: &'static str,
    algorithm: Algorithm,
    key: EncodingKey,
}

impl SigningKey {
    fn es256(id: &'static str) -> Self {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .expect("key");
        Self {
            id,
            algorithm: Algorithm::ES256,
            key: EncodingKey::from_ec_der(pkcs8.as_ref()),
        }
    }

    fn ed25519(id: &'static str) -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8v1(&SystemRandom::new()).expect("key");
        Self {
            id,
            algorithm: Algorithm::EdDSA,
            key: EncodingKey::from_ed_der(pkcs8.as_ref()),
        }
    }

    fn rs256(id: &'static str) -> Self {
        let pair = aws_lc_rs::rsa::KeyPair::generate(KeySize::Rsa2048).expect("key");
        let pkcs8 = pair.as_der().expect("DER");
        // The library expects the PKCS#1 key, which PKCS#8 wraps in a header
        // of 26 bytes for this size.
        Self {
            id,
            algorithm: Algorithm::RS256,
            key: EncodingKey::from_rsa_der(&pkcs8.as_ref()[26..]),
        }
    }

    fn jwk(&self) -> Value {
        let mut jwk = Jwk::from_encoding_key(&self.key, self.algorithm).expect("JWK");
        jwk.common.key_id = Some(self.id.to_owned());
        let mut jwk = serde_json::to_value(jwk).expect("JSON");
        jwk["use"] = "sig".into();
        jwk
    }

    fn sign(&self, claims: &Value) -> String {
        self.sign_as(Some(self.id), claims)
    }

    fn sign_as(&self, id: Option<&str>, claims: &Value) -> String {
        let mut header = Header::new(self.algorithm);
        header.kid = id.map(str::to_owned);
        encode(&header, claims, &self.key).expect("token")
    }
}

/// A token issuer on this machine.
struct Issuer {
    url: String,
    keys: Arc<Mutex<Vec<Value>>>,
    available: Arc<AtomicBool>,
    fetches: Arc<AtomicUsize>,
}

impl Issuer {
    async fn start(keys: &[&SigningKey]) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let issuer = Self {
            url: url.clone(),
            keys: Arc::new(Mutex::new(keys.iter().map(|k| k.jwk()).collect())),
            available: Arc::new(AtomicBool::new(true)),
            fetches: Arc::default(),
        };
        let (keys, available, fetches) = (
            Arc::clone(&issuer.keys),
            Arc::clone(&issuer.available),
            Arc::clone(&issuer.fetches),
        );
        let jwks = move || async move {
            fetches.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(50)).await;
            if !available.load(Ordering::SeqCst) {
                return Err(StatusCode::BAD_GATEWAY);
            }
            // A key of an unknown kind must not get in the way.
            let mut all = vec![json!({ "kty": "XYZ", "kid": "other" }), json!({ "kid": 1 })];
            all.extend(keys.lock().expect("lock").iter().cloned());
            Ok(json!({ "keys": all }).to_string())
        };
        let discovery = json!({ "issuer": url, "jwks_uri": format!("{url}/keys") }).to_string();
        let app = Router::new()
            .route("/keys", get(jwks))
            .route(
                "/.well-known/openid-configuration",
                get(move || async move { discovery }),
            )
            .route(
                "/impostor/.well-known/openid-configuration",
                get(|| async { r#"{"issuer":"https://x","jwks_uri":"https://x/keys"}"# }),
            );
        tokio::spawn(async move { axum::serve(listener, app).await });
        issuer
    }

    fn set_keys(&self, keys: &[&SigningKey]) {
        *self.keys.lock().expect("lock") = keys.iter().map(|k| k.jwk()).collect();
    }

    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }

    fn service(&self, settings: &str) -> Router {
        router(&config(&format!(
            "[auth]\nissuer = \"{0}\"\naudience = \"madrguard\"\nleeway_seconds = 0\n{settings}\n",
            self.url
        )))
        .expect("router")
    }

    fn claims(&self) -> Value {
        json!({
            "iss": self.url,
            "aud": "madrguard",
            "sub": "someone",
            "exp": now() + 600,
            "scope": "madrguard.rules.read madrguard.lint-reports.write",
        })
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs()
}

async fn rules_with(app: &Router, token: &str) -> Response {
    let request = Request::get("/rules")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty());
    send(app, request.expect("request")).await
}

#[tokio::test]
async fn valid_tokens_of_every_key_type_are_accepted() {
    let keys = [
        SigningKey::rs256("rsa"),
        SigningKey::es256("ec"),
        SigningKey::ed25519("ed"),
    ];
    let issuer = Issuer::start(&keys.iter().collect::<Vec<_>>()).await;
    let app = issuer.service("algorithms = [\"RS256\", \"ES256\", \"EdDSA\"]");
    for key in &keys {
        let response = rules_with(&app, &key.sign(&issuer.claims())).await;
        assert_eq!(response.status, StatusCode::OK, "{}", key.id);
        // A token without a key ID is unambiguous here.
        let token = key.sign_as(None, &issuer.claims());
        assert_eq!(rules_with(&app, &token).await.status, StatusCode::OK);
    }
    assert_eq!(issuer.fetches(), 1);
}

#[tokio::test]
async fn invalid_tokens_are_rejected() {
    let key = SigningKey::es256("a");
    let other = SigningKey::es256("a");
    let ed = SigningKey::ed25519("ed");
    let issuer = Issuer::start(&[&key, &ed]).await;
    let app = issuer.service("");
    let with = |name: &str, value: Value| {
        let mut claims = issuer.claims();
        claims[name] = value;
        key.sign(&claims)
    };
    let without = |name: &str| {
        let mut claims = issuer.claims();
        claims.as_object_mut().expect("object").remove(name);
        key.sign(&claims)
    };
    let valid = key.sign(&issuer.claims());
    let (_, payload_and_signature) = valid.split_once('.').expect("token");
    // {"alg":"none","typ":"JWT"}
    let unsigned = format!("eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.{payload_and_signature}");
    let hmac = {
        // The public key as a shared secret.
        let secret = EncodingKey::from_secret(key.jwk()["x"].as_str().expect("x").as_bytes());
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some("a".into());
        encode(&header, &issuer.claims(), &secret.expect("secret")).expect("token")
    };
    for (token, expected) in [
        (with("exp", (now() - 5).into()), "expired"),
        (with("exp", "never".into()), "lacks"),
        (with("nbf", (now() + 100).into()), "not valid yet"),
        (with("aud", "other".into()), "audience"),
        (with("aud", json!(["other"])), "audience"),
        (with("iss", "https://other.example".into()), "issuer"),
        (with("iss", json!([issuer.url, "x"])), "issuer"),
        (without("exp"), "lacks"),
        (without("aud"), "lacks"),
        (without("iss"), "lacks"),
        (other.sign(&issuer.claims()), "signature"),
        (ed.sign(&issuer.claims()), "algorithm"),
        (hmac, "algorithm"),
        (unsigned, "malformed"),
        (key.sign_as(Some("b"), &issuer.claims()), "unknown key"),
        (key.sign_as(Some("ed"), &issuer.claims()), "unknown key"),
        ("abc".to_owned(), "malformed"),
        ("a".repeat(20_000), "too long"),
    ] {
        let response = rules_with(&app, &token).await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED, "{expected}");
        let challenge = response.header("www-authenticate");
        assert!(challenge.contains("invalid_token"), "{challenge}");
        assert!(challenge.contains(expected), "{expected}: {challenge}");
    }
    assert_eq!(rules_with(&app, &valid).await.status, StatusCode::OK);
    let array = with("aud", json!(["other", "madrguard"]));
    assert_eq!(rules_with(&app, &array).await.status, StatusCode::OK);
}

#[tokio::test]
async fn scopes_and_public_resources() {
    let key = SigningKey::es256("a");
    let issuer = Issuer::start(&[&key]).await;
    let app = issuer.service("");
    let token = key.sign(&issuer.claims());
    let request = |path: &str, token: Option<&str>| {
        let mut request = post(path, &lint_request());
        if let Some(token) = token {
            let value = format!("Bearer {token}").parse().expect("header");
            request.headers_mut().insert("authorization", value);
        }
        request
    };
    let response = send(&app, request("/lint-reports", Some(&token))).await;
    assert_eq!(response.status, StatusCode::OK);
    for path in ["/parsed-documents", "/fixed-documents"] {
        let response = send(&app, request(path, Some(&token))).await;
        assert_eq!(response.status, StatusCode::FORBIDDEN);
        let challenge = response.header("www-authenticate");
        assert!(challenge.contains("scope=\"madrguard.documents.write\""));
    }
    for path in ["/lint-reports", "/parsed-documents", "/fixed-documents"] {
        let response = send(&app, request(path, None)).await;
        assert_eq!(response.status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            response.header("www-authenticate"),
            "Bearer realm=\"madrguard\""
        );
    }
    assert_eq!(
        fetch(&app, "/rules/MG101").await.status,
        StatusCode::UNAUTHORIZED
    );
    for path in ["/openapi.yaml", "/health/live", "/health/ready"] {
        assert_eq!(fetch(&app, path).await.status, StatusCode::OK);
    }

    // Scopes in a different claim, as an array.
    let app = issuer.service("scope_claim = \"scp\"");
    assert_eq!(rules_with(&app, &token).await.status, StatusCode::FORBIDDEN);
    let mut claims = issuer.claims();
    claims["scp"] = json!(["madrguard.rules.read"]);
    assert_eq!(
        rules_with(&app, &key.sign(&claims)).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn parallel_requests_share_one_fetch() {
    let key = SigningKey::es256("a");
    let issuer = Issuer::start(&[&key]).await;
    let app = issuer.service("");
    let token = key.sign(&issuer.claims());
    let requests: Vec<_> = (0..20)
        .map(|_| {
            let (app, token) = (app.clone(), token.clone());
            tokio::spawn(async move { rules_with(&app, &token).await.status })
        })
        .collect();
    for request in requests {
        assert_eq!(request.await.expect("status"), StatusCode::OK);
    }
    assert_eq!(issuer.fetches(), 1);
}

#[tokio::test]
async fn rotated_keys_are_found_without_flooding_the_issuer() {
    let (old, new) = (SigningKey::es256("old"), SigningKey::es256("new"));
    let issuer = Issuer::start(&[&old]).await;
    let app = issuer.service("jwks_refresh_interval_seconds = 1");
    let status =
        async |key: &SigningKey| rules_with(&app, &key.sign(&issuer.claims())).await.status;
    assert_eq!(status(&old).await, StatusCode::OK);

    issuer.set_keys(&[&new]);
    // Too early for another fetch.
    for _ in 0..5 {
        assert_eq!(status(&new).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(issuer.fetches(), 1);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(status(&new).await, StatusCode::OK);
    assert_eq!(status(&old).await, StatusCode::UNAUTHORIZED);
    assert_eq!(issuer.fetches(), 2);
}

#[tokio::test]
async fn known_keys_survive_an_outage_for_a_limited_time() {
    let key = SigningKey::es256("a");
    let issuer = Issuer::start(&[&key]).await;
    let app = issuer.service(
        "jwks_cache_seconds = 1\njwks_max_stale_seconds = 2\njwks_refresh_interval_seconds = 1",
    );
    let status = async || rules_with(&app, &key.sign(&issuer.claims())).await.status;
    assert_eq!(status().await, StatusCode::OK);
    issuer.available.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(status().await, StatusCode::OK);
    assert_eq!(issuer.fetches(), 2);
    // The failed attempt is not repeated at once.
    assert_eq!(status().await, StatusCode::OK);
    assert_eq!(issuer.fetches(), 2);
    tokio::time::sleep(Duration::from_millis(2200)).await;
    assert_eq!(status().await, StatusCode::SERVICE_UNAVAILABLE);
    issuer.available.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(status().await, StatusCode::OK);
}

#[tokio::test]
async fn missing_keys_are_not_the_fault_of_the_token() {
    let key = SigningKey::es256("a");
    let issuer = Issuer::start(&[&key]).await;
    issuer.available.store(false, Ordering::SeqCst);
    let app = issuer.service("jwks_refresh_interval_seconds = 1");
    let token = key.sign(&issuer.claims());
    let response = rules_with(&app, &token).await;
    assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.header("retry-after"), "1");
    assert_eq!(
        fetch(&app, "/health/ready").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(fetch(&app, "/health/live").await.status, StatusCode::OK);
    assert_eq!(issuer.fetches(), 1);
    issuer.available.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(fetch(&app, "/health/ready").await.status, StatusCode::OK);
    assert_eq!(rules_with(&app, &token).await.status, StatusCode::OK);
}

#[tokio::test]
async fn key_locations_are_checked() {
    let key = SigningKey::es256("a");
    let issuer = Issuer::start(&[&key]).await;
    // An explicit URL makes discovery unnecessary; the issuer is only a name.
    let mut claims = issuer.claims();
    claims["iss"] = "my-issuer".into();
    let service = |issuer_name: &str, settings: &str| {
        router(&config(&format!(
            "[auth]\nissuer = \"{issuer_name}\"\naudience = \"madrguard\"\n{settings}"
        )))
        .expect("router")
    };
    let app = service(
        "my-issuer",
        &format!("jwks_url = \"{}/keys\"\n", issuer.url),
    );
    assert_eq!(
        rules_with(&app, &key.sign(&claims)).await.status,
        StatusCode::OK
    );

    // The discovery document must belong to the issuer.
    let impostor = format!("{}/impostor", issuer.url);
    claims["iss"] = impostor.as_str().into();
    let app = service(&impostor, "");
    let response = rules_with(&app, &key.sign(&claims)).await;
    assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE);
}

// --- Specification --------------------------------------------------------

#[test]
fn specification_describes_itself() {
    let spec = specification();
    assert_eq!(spec["info"]["x-audience"], "company-internal");
    assert_eq!(spec["info"]["x-api-id"].as_str().map(str::len), Some(36));
    for (path, item) in spec["paths"].as_object().expect("paths") {
        for operation in item.as_object().expect("operations").values() {
            assert!(operation["operationId"].is_string(), "{path}");
        }
    }
    // Every schema is valid, and every reference leads somewhere.
    for name in spec["components"]["schemas"]
        .as_object()
        .expect("schemas")
        .keys()
    {
        let mut schema = json!({ "$ref": format!("#/components/schemas/{name}") });
        schema["components"] = spec["components"].clone();
        jsonschema::draft202012::new(&schema).expect(name);
    }
}

//! Sessions between a scripted client and the server over an in-memory
//! connection, with projects in temporary directories.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use madrguard_lsp::{Exit, serve};
use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(20);

/// A complete ADR without findings, except for the given extra line.
fn adr(title: &str, extra: &str) -> String {
    let extra = if extra.is_empty() {
        String::new()
    } else {
        format!(" {extra}")
    };
    format!(
        "# {title}\n\n## Context and Problem Statement\n\nWhich one?{extra}\n\n\
         ## Considered Options\n\n* A\n* B\n\n## Decision Outcome\n\n\
         Chosen option: \"A\", because it is simple.\n"
    )
}

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    /// A project with `madrguard.toml` for `adr/`.
    fn configured() -> Self {
        let project = Self::unconfigured();
        project.write("madrguard.toml", "[files]\ninclude = [\"adr/**/*.md\"]\n");
        project
    }

    fn unconfigured() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Ends the search for configuration files.
        fs::create_dir(dir.path().join(".git")).expect("mkdir");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write");
    }

    /// The URI in the spelling of VS Code.
    fn uri(&self, name: &str) -> String {
        let path = self.path(name).to_str().expect("UTF-8").replace('\\', "/");
        let path = path.replace(':', "%3A").replace(' ', "%20");
        format!("file:///{}", path.trim_start_matches('/'))
    }
}

struct Client {
    connection: Connection,
    server: JoinHandle<Exit>,
    next_id: i32,
    capabilities: Value,
}

impl Client {
    fn start() -> Self {
        Self::with(json!({
            "general": { "positionEncodings": ["utf-16"] },
            "workspace": { "workspaceEdit": { "documentChanges": true } },
            "textDocument": {
                "publishDiagnostics": {
                    "relatedInformation": true, "codeDescriptionSupport": true
                },
                "codeAction": { "codeActionLiteralSupport": {
                    "codeActionKind": { "valueSet": ["quickfix", "source.fixAll"] }
                } },
            },
        }))
    }

    fn with(capabilities: Value) -> Self {
        let (server, client) = Connection::memory();
        let server = std::thread::spawn(move || serve(&server).expect("session"));
        let mut client = Self {
            connection: client,
            server,
            next_id: 0,
            capabilities: Value::Null,
        };
        let result = client.request("initialize", json!({ "capabilities": capabilities }));
        client.capabilities = result["capabilities"].clone();
        client.notify("initialized", json!({}));
        client
    }

    fn notify(&self, method: &str, params: Value) {
        let message = Notification::new(method.to_owned(), params);
        self.connection.sender.send(message.into()).expect("send");
    }

    fn receive(&self) -> Message {
        self.connection
            .receiver
            .recv_timeout(TIMEOUT)
            .expect("message from the server")
    }

    fn respond(&mut self, method: &str, params: Value) -> Response {
        self.next_id += 1;
        let id = RequestId::from(self.next_id);
        let request = Request::new(id.clone(), method.to_owned(), params);
        self.connection.sender.send(request.into()).expect("send");
        loop {
            // Diagnostics may arrive first.
            if let Message::Response(response) = self.receive() {
                assert_eq!(response.id, id);
                return response;
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.respond(method, params)
            .response_result
            .expect("success")
    }

    fn next_notification(&self, method: &str) -> Value {
        loop {
            match self.receive() {
                Message::Notification(n) if n.method == method => return n.params,
                _ => {}
            }
        }
    }

    /// The next published diagnostics of a document.
    fn diagnostics(&self, uri: &str) -> Vec<Value> {
        loop {
            let mut params = self.next_notification("textDocument/publishDiagnostics");
            if params["uri"] == uri {
                return serde_json::from_value(params["diagnostics"].take()).expect("array");
            }
        }
    }

    fn open(&self, uri: &str, text: &str) {
        let document = json!({ "uri": uri, "languageId": "markdown", "version": 1, "text": text });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
    }

    fn change(&self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri, "version": version },
                "contentChanges": [{ "text": text }],
            }),
        );
    }

    fn notify_document(&self, method: &str, uri: &str) {
        self.notify(method, json!({ "textDocument": { "uri": uri } }));
    }

    fn actions(&mut self, uri: &str, line: u32, only: Option<&str>) -> Vec<Value> {
        let position = json!({ "line": line, "character": 0 });
        let mut context = json!({ "diagnostics": [] });
        if let Some(only) = only {
            context["only"] = json!([only]);
        }
        let result = self.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": { "start": position, "end": position },
                "context": context,
            }),
        );
        serde_json::from_value(result).expect("array")
    }

    fn stop(mut self) {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        assert_eq!(self.server.join().expect("server"), Exit::AfterShutdown);
    }
}

fn codes(diagnostics: &[Value]) -> Vec<&str> {
    diagnostics
        .iter()
        .map(|d| d["code"].as_str().expect("code"))
        .collect()
}

#[test]
fn diagnostics_follow_the_text_and_are_cleared() {
    let project = Project::configured();
    let uri = project.uri("adr/0001-x.md");
    let complete = adr("Use Ä", "");
    project.write("adr/0001-x.md", &complete);
    let client = Client::start();

    client.open(&uri, &complete);
    assert_eq!(client.diagnostics(&uri), Vec::<Value>::new());

    client.change(
        &uri,
        2,
        "# Use Ä\n\n## Context and Problem Statement\n\nWhy?\n",
    );
    let found = client.diagnostics(&uri);
    assert_eq!(codes(&found), ["MG103", "MG104"]);
    assert_eq!(found[0]["source"], "madrguard");
    let link = found[0]["codeDescription"]["href"].as_str().expect("link");
    assert!(link.contains("#mg103-"), "{link}");

    client.change(&uri, 3, &complete);
    assert!(client.diagnostics(&uri).is_empty());

    client.change(&uri, 4, "# Use Ä\n");
    assert!(!client.diagnostics(&uri).is_empty());
    client.notify_document("textDocument/didClose", &uri);
    assert!(client.diagnostics(&uri).is_empty());
    client.stop();
}

#[test]
fn links_with_very_deep_paths_are_checked() {
    let project = Project::configured();
    let uri = project.uri("adr/0001-x.md");
    let client = Client::start();
    let link = format!("[a]({}x.md)", "a/".repeat(200_000));
    client.open(&uri, &adr("Use A", &link));
    assert_eq!(codes(&client.diagnostics(&uri)), ["MG301"]);
    client.stop();
}

#[test]
fn only_selected_files_are_checked() {
    let project = Project::configured();
    let client = Client::start();
    for name in ["README.md", "adr/0001-new.md"] {
        client.open(&project.uri(name), "# Incomplete\n");
    }
    assert!(client.diagnostics(&project.uri("README.md")).is_empty());
    // Never saved, but selected by `files.include`.
    let found = client.diagnostics(&project.uri("adr/0001-new.md"));
    assert!(codes(&found).contains(&"MG102"), "{found:?}");
    client.stop();
}

#[test]
fn without_configuration_only_numbered_files_are_checked() {
    let project = Project::unconfigured();
    project.write("notes.md", "# Notes\n");
    project.write("adr/0001-x.md", "# X\n");
    let client = Client::start();
    client.open(&project.uri("notes.md"), "# Notes\n");
    assert!(client.diagnostics(&project.uri("notes.md")).is_empty());
    client.open(&project.uri("adr/0001-x.md"), "# X\n");
    let found = client.diagnostics(&project.uri("adr/0001-x.md"));
    assert!(!found.is_empty());
    client.stop();
}

#[test]
fn unreadable_documents_have_one_diagnostic() {
    let project = Project::unconfigured();
    project.write(
        "madrguard.toml",
        "[files]\nformats = [\"yadr\"]\ninclude = [\"adr/*.yaml\"]\n",
    );
    let client = Client::start();
    let uri = project.uri("adr/0001-x.yaml");
    client.open(&uri, "title: [x\n");
    assert_eq!(codes(&client.diagnostics(&uri)), ["MG114"]);
    client.stop();
}

#[test]
fn invalid_review_dates_in_yadr_are_shown() {
    let project = Project::unconfigured();
    project.write(
        "madrguard.toml",
        "[files]\nformats = [\"yadr\"]\ninclude = [\"adr/*.yaml\"]\n[lint]\nselect = [\"MG116\", \"MG206\", \"MG207\"]\n",
    );
    let client = Client::start();
    let uri = project.uri("adr/0001-x.yaml");
    client.open(
        &uri,
        "metadata:\n  date: 01.05.2024\n  review-date: 01.05.2024\n",
    );
    let found = client.diagnostics(&uri);
    assert_eq!(codes(&found), ["MG206"]);
    assert_eq!(
        found[0]["range"]["start"],
        json!({ "line": 2, "character": 15 })
    );
    client.stop();
}

#[test]
fn unsaved_texts_of_other_documents_count() {
    let project = Project::configured();
    let linking = adr("X", "See [B](0002-b.md#more).");
    project.write("adr/0001-a.md", &linking);
    project.write("adr/0002-b.md", &adr("B", ""));
    let (a, b) = (project.uri("adr/0001-a.md"), project.uri("adr/0002-b.md"));
    let client = Client::start();

    client.open(&a, &linking);
    assert_eq!(codes(&client.diagnostics(&a)), ["MG302"]);
    client.open(&b, &(adr("B", "") + "\n## More\n\nText.\n"));
    assert!(client.diagnostics(&a).is_empty());
    // Without the buffer, the file on disk counts again.
    client.notify_document("textDocument/didClose", &b);
    assert_eq!(codes(&client.diagnostics(&a)), ["MG302"]);
    client.stop();
}

#[test]
fn duplicate_numbers_refer_to_the_other_file() {
    let project = Project::configured();
    let text = adr("X", "");
    project.write("adr/0001-a.md", &text);
    project.write("adr/0001-b.md", &text);
    let client = Client::start();
    let uris = [project.uri("adr/0001-a.md"), project.uri("adr/0001-b.md")];
    for uri in &uris {
        client.open(uri, &text);
    }
    let found: Vec<Value> = uris.iter().flat_map(|u| client.diagnostics(u)).collect();
    assert_eq!(codes(&found), ["MG502"]);
    let related = &found[0]["relatedInformation"][0]["location"]["uri"];
    assert!(related.as_str().expect("uri").contains("0001-"));
    client.stop();
}

#[test]
fn fixes_are_offered_for_the_current_text() {
    let project = Project::configured();
    let uri = project.uri("adr/0001-x.md");
    let mut client = Client::start();
    client.open(&uri, &adr("X", ""));
    // `- ` markers after a character of two UTF-16 units; requested before
    // the change was analyzed.
    let text = adr("X", "😀").replace("* A\n* B", "- A\n- B");
    client.change(&uri, 7, &text);

    let line = u32::try_from(text.lines().position(|l| l == "- A").expect("line")).expect("u32");
    let actions = client.actions(&uri, line, Some("quickfix"));
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0]["kind"], "quickfix");
    assert_eq!(actions[0]["diagnostics"][0]["code"], "MG401");
    let change = &actions[0]["edit"]["documentChanges"][0];
    assert_eq!(change["textDocument"], json!({ "uri": uri, "version": 7 }));
    assert_eq!(change["edits"][0]["range"]["start"]["line"], line);

    let all = client.actions(&uri, 0, Some("source.fixAll"));
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["kind"], "source.fixAll.madrguard");
    let edits = all[0]["edit"]["documentChanges"][0]["edits"].as_array();
    assert_eq!(edits.map(Vec::len), Some(2));

    assert!(client.actions(&uri, 0, None).is_empty());
    assert_eq!(client.actions(&uri, line, None).len(), 2);
    assert!(client.actions(&uri, line, Some("refactor")).is_empty());
    client.stop();
}

#[test]
fn simple_clients_get_simple_answers() {
    let project = Project::configured();
    let uri = project.uri("adr/0001-x.md");
    let mut client = Client::with(json!({
        "textDocument": { "codeAction": { "codeActionLiteralSupport": {
            "codeActionKind": { "valueSet": [] }
        } } },
    }));
    client.open(&uri, &adr("X", "").replace("* A", "- A"));
    let found = client.diagnostics(&uri);
    assert!(found[0].get("codeDescription").is_none());
    let actions = client.actions(&uri, 0, Some("source.fixAll.madrguard"));
    assert!(actions[0]["edit"]["changes"][&uri].is_array());
    client.stop();

    let client = Client::with(json!({}));
    assert!(client.capabilities.get("codeActionProvider").is_none());
    assert_eq!(client.capabilities["positionEncoding"], "utf-16");
    client.stop();
}

#[test]
fn invalid_configuration_is_reported_until_fixed() {
    let project = Project::configured();
    let uri = project.uri("adr/0001-x.md");
    project.write("madrguard.toml", "[lint]\nselect = [\"NOPE\"]\n");
    let client = Client::start();
    client.open(&uri, "# X\n");
    assert!(client.diagnostics(&uri).is_empty());

    let config = client.next_notification("textDocument/publishDiagnostics");
    let config_uri = config["uri"].as_str().expect("uri").to_owned();
    assert!(config_uri.ends_with("/madrguard.toml"), "{config_uri}");
    assert_eq!(config["diagnostics"].as_array().map(Vec::len), Some(1));
    let shown = client.next_notification("window/showMessage");
    assert!(shown["message"].as_str().expect("text").contains("NOPE"));

    project.write("madrguard.toml", "[lint]\nselect = [\"MG102\"]\n");
    let changes = json!({ "changes": [{ "uri": project.uri("madrguard.toml"), "type": 2 }] });
    client.notify("workspace/didChangeWatchedFiles", changes);
    assert_eq!(codes(&client.diagnostics(&uri)), ["MG102"]);
    assert!(client.diagnostics(&config_uri).is_empty());
    client.stop();
}

#[test]
fn deeply_nested_globs_are_reported_as_invalid_configuration() {
    let project = Project::configured();
    let uri = project.uri("adr/0001-x.md");
    let client = Client::start();
    client.open(&uri, "# X\n");
    assert!(!client.diagnostics(&uri).is_empty());

    let glob = format!("{}a{}", "{".repeat(30_000), "}".repeat(30_000));
    project.write(
        "madrguard.toml",
        &format!("[files]\nexclude = ['{glob}']\n"),
    );
    let changes = json!({ "changes": [{ "uri": project.uri("madrguard.toml"), "type": 2 }] });
    client.notify("workspace/didChangeWatchedFiles", changes.clone());
    let shown = client.next_notification("window/showMessage");
    let message = shown["message"].as_str().expect("text");
    assert!(message.contains("`files.exclude`"), "{message}");
    assert!(message.len() < 1000, "{message}");

    project.write("madrguard.toml", "[lint]\nselect = [\"MG102\"]\n");
    client.notify("workspace/didChangeWatchedFiles", changes);
    while codes(&client.diagnostics(&uri)) != ["MG102"] {}
    client.stop();
}

#[test]
fn nested_projects_use_their_own_configuration() {
    let project = Project::configured();
    project.write("madrguard.toml", "[lint]\nselect = [\"MG102\"]\n");
    project.write("sub/madrguard.toml", "[lint]\nselect = [\"MG103\"]\n");
    let client = Client::start();
    for (name, expected) in [("0001-x.md", "MG102"), ("sub/0001-x.md", "MG103")] {
        let uri = project.uri(name);
        client.open(&uri, "# X\n");
        assert_eq!(codes(&client.diagnostics(&uri)), [expected]);
    }
    client.stop();
}

#[test]
fn files_are_watched_if_the_client_can() {
    let client = Client::with(json!({
        "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } },
    }));
    let Message::Request(request) = client.receive() else {
        panic!("expected a request");
    };
    assert_eq!(request.method, "client/registerCapability");
    let registration = &request.params["registrations"][0];
    assert_eq!(registration["method"], "workspace/didChangeWatchedFiles");
    client.stop();
}

#[test]
fn protocol_errors_do_not_end_the_session() {
    let project = Project::configured();
    let mut client = Client::start();
    let unknown = client.respond("textDocument/hover", json!({}));
    assert_eq!(unknown.response_result.expect_err("error").code, -32601);
    let invalid = client.respond("textDocument/codeAction", json!({}));
    assert_eq!(invalid.response_result.expect_err("error").code, -32602);
    client.notify("textDocument/didOpen", json!({ "nonsense": true }));
    client.open("untitled:Untitled-1", "# X\n");
    let uri = project.uri("adr/0001-x.md");
    client.open(&uri, "# X\n");
    assert!(!client.diagnostics(&uri).is_empty());
    client.stop();
}

#[test]
fn a_vanished_client_ends_the_session() {
    let Client {
        connection, server, ..
    } = Client::start();
    drop(connection);
    assert_eq!(server.join().expect("server"), Exit::WithoutShutdown);
}

/// Measures one analysis of a large project; run it with
/// `cargo test --release -p madrguard-lsp -- --ignored --nocapture`.
#[test]
#[ignore = "measurement"]
fn large_project() {
    let project = Project::configured();
    for i in 1..=1000 {
        let link = format!("See [next]({:04}-x.md#decision-outcome).", i % 1000 + 1);
        project.write(&format!("adr/{i:04}-x.md"), &adr("X", &link.repeat(20)));
    }
    let text = fs::read_to_string(project.path("adr/0001-x.md")).expect("read");
    let uri = project.uri("adr/0001-x.md");
    let mut client = Client::start();
    let start = std::time::Instant::now();
    client.open(&uri, &text);
    client.diagnostics(&uri);
    eprintln!("open: {:?}", start.elapsed());
    for version in 2..7 {
        client.change(&uri, version, &(text.clone() + "\nMore.\n"));
        let start = std::time::Instant::now();
        // Forces the analysis without the pause.
        client.actions(&uri, 0, None);
        eprintln!("change: {:?}", start.elapsed());
    }
    client.stop();
    assert!(Path::new(&project.path("adr")).is_dir());
}

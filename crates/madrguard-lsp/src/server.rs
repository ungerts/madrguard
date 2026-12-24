//! The message loop.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidChangeWatchedFiles, DidChangeWorkspaceFolders, DidCloseTextDocument,
    DidOpenTextDocument, DidSaveTextDocument, Exit as ExitNotification, Notification as _,
    PublishDiagnostics, ShowMessage,
};
use lsp_types::request::{CodeActionRequest, RegisterCapability, Request as _, Shutdown};
use lsp_types::{
    ClientCapabilities, CodeActionKind, CodeActionOptions, CodeActionOrCommand, CodeActionParams,
    CodeActionProviderCapability, Diagnostic, DiagnosticSeverity, DidChangeTextDocumentParams,
    DidChangeWatchedFilesParams, DidChangeWatchedFilesRegistrationOptions,
    DidChangeWorkspaceFoldersParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DidSaveTextDocumentParams, FileSystemWatcher, GlobPattern, InitializeParams, InitializeResult,
    MessageType, OneOf, PublishDiagnosticsParams, Registration, RegistrationParams,
    ServerCapabilities, ServerInfo, ShowMessageParams, TextDocumentSyncCapability,
    TextDocumentSyncKind, TextDocumentSyncOptions, TextDocumentSyncSaveOptions, Uri,
    WorkspaceFoldersServerCapabilities, WorkspaceServerCapabilities,
};
use madrguard_core::output::{TOOL_NAME, TOOL_VERSION};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::convert::{self, ClientFeatures, FIX_ALL, Target};
use crate::position::Encoding;
use crate::state::{ConfigProblem, State};
use crate::{Exit, ServerError, uri};

/// How long typing must pause before the project is analyzed.
const DEBOUNCE: Duration = Duration::from_millis(200);

/// Files whose changes on disk matter: configuration, ADRs, and the rules
/// that decide which files are found.
const WATCHED: [&str; 3] = [
    "**/madrguard.toml",
    "**/*.{md,markdown,yaml,yml}",
    "**/.gitignore",
];

/// Serves one client until it ends the session.
///
/// # Errors
///
/// Returns [`ServerError`] if the client does not initialize the session
/// properly.
pub fn serve(connection: &Connection) -> Result<Exit, ServerError> {
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let features = client_features(&params.capabilities);
    let result = InitializeResult {
        capabilities: server_capabilities(features),
        server_info: Some(ServerInfo {
            name: TOOL_NAME.to_owned(),
            version: Some(TOOL_VERSION.to_owned()),
        }),
    };
    connection.initialize_finish(id, serde_json::to_value(result)?)?;

    let mut server = Server {
        connection,
        features,
        state: State::new(folders(&params)),
        deadline: None,
        problems: Vec::new(),
        shutdown: false,
    };
    if features.watch_files {
        server.watch_files();
    }
    Ok(server.run())
}

fn client_features(client: &ClientCapabilities) -> ClientFeatures {
    let text = client.text_document.as_ref();
    let workspace = client.workspace.as_ref();
    let diagnostics = text.and_then(|t| t.publish_diagnostics.as_ref());
    ClientFeatures {
        encoding: Encoding::negotiate(
            client
                .general
                .as_ref()
                .and_then(|g| g.position_encodings.as_deref()),
        ),
        related_information: diagnostics
            .and_then(|d| d.related_information)
            .unwrap_or(false),
        code_description: diagnostics
            .and_then(|d| d.code_description_support)
            .unwrap_or(false),
        document_changes: workspace
            .and_then(|w| w.workspace_edit.as_ref())
            .and_then(|e| e.document_changes)
            .unwrap_or(false),
        code_actions: text
            .and_then(|t| t.code_action.as_ref())
            .is_some_and(|c| c.code_action_literal_support.is_some()),
        watch_files: workspace
            .and_then(|w| w.did_change_watched_files)
            .and_then(|w| w.dynamic_registration)
            .unwrap_or(false),
        workspace_folders: workspace.and_then(|w| w.workspace_folders).unwrap_or(false),
    }
}

fn server_capabilities(features: ClientFeatures) -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(features.encoding.kind()),
        // ADRs are small; full texts avoid applying incremental edits.
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::FULL),
                save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                ..TextDocumentSyncOptions::default()
            },
        )),
        code_action_provider: features.code_actions.then(|| {
            CodeActionProviderCapability::Options(CodeActionOptions {
                code_action_kinds: Some(vec![CodeActionKind::QUICKFIX, FIX_ALL]),
                ..CodeActionOptions::default()
            })
        }),
        workspace: features
            .workspace_folders
            .then_some(WorkspaceServerCapabilities {
                workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                    supported: Some(true),
                    change_notifications: Some(OneOf::Left(true)),
                }),
                file_operations: None,
            }),
        ..ServerCapabilities::default()
    }
}

fn folders(params: &InitializeParams) -> Vec<PathBuf> {
    if let Some(folders) = &params.workspace_folders {
        return folders
            .iter()
            .filter_map(|folder| uri::to_path(&folder.uri))
            .collect();
    }
    // Older clients only know a single root.
    #[allow(deprecated)]
    let root = params.root_uri.as_ref();
    root.and_then(uri::to_path).into_iter().collect()
}

struct Server<'a> {
    connection: &'a Connection,
    features: ClientFeatures,
    state: State,
    /// When to analyze; `None` if nothing changed.
    deadline: Option<Instant>,
    /// Configuration problems the user has been told about.
    problems: Vec<ConfigProblem>,
    shutdown: bool,
}

impl Server<'_> {
    fn run(&mut self) -> Exit {
        loop {
            let message = match self.deadline {
                None => match self.connection.receiver.recv() {
                    Ok(message) => message,
                    Err(_) => break,
                },
                Some(deadline) => match self.connection.receiver.recv_deadline(deadline) {
                    Ok(message) => message,
                    Err(e) if e.is_timeout() => {
                        self.analyze();
                        continue;
                    }
                    Err(_) => break,
                },
            };
            match message {
                Message::Request(request) => self.request(request),
                Message::Notification(n) if n.method == ExitNotification::METHOD => break,
                Message::Notification(notification) => self.notification(notification),
                Message::Response(response) => {
                    if let Err(error) = response.response_result {
                        eprintln!(
                            "madrguard: the client rejected a request: {}",
                            error.message
                        );
                    }
                }
            }
        }
        if self.shutdown {
            Exit::AfterShutdown
        } else {
            Exit::WithoutShutdown
        }
    }

    fn request(&mut self, request: Request) {
        let Request { id, method, params } = request;
        if self.shutdown {
            self.fail(id, ErrorCode::InvalidRequest, "the server is shutting down");
            return;
        }
        match method.as_str() {
            Shutdown::METHOD => {
                self.shutdown = true;
                self.deadline = None;
                self.send(Response::new_ok(id, ()));
            }
            CodeActionRequest::METHOD => match serde_json::from_value(params) {
                Ok(params) => {
                    let actions = self.code_actions(&params);
                    self.send(Response::new_ok(id, actions));
                }
                Err(e) => self.fail(id, ErrorCode::InvalidParams, &e.to_string()),
            },
            _ => self.fail(
                id,
                ErrorCode::MethodNotFound,
                &format!("unsupported request `{method}`"),
            ),
        }
    }

    fn code_actions(&mut self, params: &CodeActionParams) -> Vec<CodeActionOrCommand> {
        // Edits must match the current text, not that of the last analysis.
        if self.deadline.is_some() {
            self.analyze();
        }
        let Some(document) =
            uri::to_path(&params.text_document.uri).and_then(|path| self.state.document(&path))
        else {
            return Vec::new();
        };
        let target = Target {
            uri: &document.uri,
            version: document.version,
            text: &document.text,
            findings: &document.findings,
        };
        let only = params.context.only.as_deref();
        convert::code_actions(target, params.range, only, self.features)
            .into_iter()
            .map(CodeActionOrCommand::CodeAction)
            .collect()
    }

    fn notification(&mut self, notification: Notification) {
        if self.shutdown {
            return;
        }
        let Notification { method, params } = notification;
        match method.as_str() {
            DidOpenTextDocument::METHOD => {
                if let Some(DidOpenTextDocumentParams { text_document }) = parse(&method, params)
                    && let Some(path) = uri::to_path(&text_document.uri)
                {
                    self.state.open(
                        path,
                        text_document.uri,
                        text_document.version,
                        text_document.text.into(),
                    );
                    self.analyze_soon();
                }
            }
            DidChangeTextDocument::METHOD => {
                if let Some(DidChangeTextDocumentParams {
                    text_document,
                    content_changes,
                }) = parse(&method, params)
                    && let Some(path) = uri::to_path(&text_document.uri)
                    && let Some(change) = content_changes.into_iter().next_back()
                {
                    self.state
                        .change(&path, text_document.version, change.text.into());
                    self.deadline = Some(Instant::now() + DEBOUNCE);
                }
            }
            DidSaveTextDocument::METHOD => {
                if let Some(DidSaveTextDocumentParams { text_document, .. }) =
                    parse(&method, params)
                {
                    self.files_changed(&[text_document.uri]);
                }
            }
            DidCloseTextDocument::METHOD => {
                if let Some(DidCloseTextDocumentParams { text_document }) = parse(&method, params)
                    && let Some(document) =
                        uri::to_path(&text_document.uri).and_then(|path| self.state.close(&path))
                {
                    self.publish(document.uri, Vec::new(), None);
                    self.analyze_soon();
                }
            }
            DidChangeWatchedFiles::METHOD => {
                if let Some(DidChangeWatchedFilesParams { changes }) = parse(&method, params) {
                    let uris: Vec<Uri> = changes.into_iter().map(|change| change.uri).collect();
                    self.files_changed(&uris);
                }
            }
            DidChangeWorkspaceFolders::METHOD => {
                if let Some(DidChangeWorkspaceFoldersParams { event }) = parse(&method, params) {
                    let paths = |folders: Vec<lsp_types::WorkspaceFolder>| -> Vec<PathBuf> {
                        folders
                            .iter()
                            .filter_map(|folder| uri::to_path(&folder.uri))
                            .collect()
                    };
                    let removed = paths(event.removed);
                    self.state.folders.retain(|f| !removed.contains(f));
                    self.state.folders.extend(paths(event.added));
                    self.state.reload();
                    self.analyze_soon();
                }
            }
            // Unknown notifications may be ignored.
            _ => {}
        }
    }

    fn files_changed(&mut self, uris: &[Uri]) {
        let paths: Vec<PathBuf> = uris.iter().filter_map(uri::to_path).collect();
        self.state.files_changed(&paths);
        self.analyze_soon();
    }

    /// Analyzes as soon as no further message is waiting.
    fn analyze_soon(&mut self) {
        self.deadline = Some(Instant::now());
    }

    fn analyze(&mut self) {
        self.deadline = None;
        for path in self.state.analyze(self.features) {
            if let Some(document) = self.state.document(&path) {
                let diagnostics = document
                    .findings
                    .iter()
                    .map(|finding| finding.diagnostic.clone())
                    .collect();
                self.publish(document.uri.clone(), diagnostics, Some(document.version));
            }
        }
        self.report_problems();
    }

    /// Shows invalid configurations in the configuration file and, once, as
    /// a message, because the file is usually not open.
    fn report_problems(&mut self) {
        let problems = self.state.config_problems();
        if problems == self.problems {
            return;
        }
        let paths = |problems: &[ConfigProblem]| -> BTreeSet<PathBuf> {
            problems.iter().filter_map(|p| p.path.clone()).collect()
        };
        for fixed in paths(&self.problems).difference(&paths(&problems)) {
            if let Some(uri) = uri::from_path(fixed) {
                self.publish(uri, Vec::new(), None);
            }
        }
        for problem in &problems {
            if self.problems.contains(problem) {
                continue;
            }
            if let Some(uri) = problem.path.as_deref().and_then(uri::from_path) {
                let diagnostic = Diagnostic {
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some(TOOL_NAME.to_owned()),
                    message: problem.message.clone(),
                    ..Diagnostic::default()
                };
                self.publish(uri, vec![diagnostic], None);
            }
            self.notify::<ShowMessage>(ShowMessageParams {
                typ: MessageType::ERROR,
                message: format!("madrguard: {}", problem.message),
            });
        }
        self.problems = problems;
    }

    fn watch_files(&self) {
        let watchers = WATCHED
            .iter()
            .map(|glob| FileSystemWatcher {
                glob_pattern: GlobPattern::String((*glob).to_owned()),
                kind: None,
            })
            .collect();
        let options = DidChangeWatchedFilesRegistrationOptions { watchers };
        let params = RegistrationParams {
            registrations: vec![Registration {
                id: "watch-files".to_owned(),
                method: DidChangeWatchedFiles::METHOD.to_owned(),
                register_options: serde_json::to_value(options).ok(),
            }],
        };
        self.send(Request::new(
            RequestId::from("watch-files".to_owned()),
            RegisterCapability::METHOD.to_owned(),
            params,
        ));
    }

    fn publish(&self, uri: Uri, diagnostics: Vec<Diagnostic>, version: Option<i32>) {
        self.notify::<PublishDiagnostics>(PublishDiagnosticsParams {
            uri,
            diagnostics,
            version,
        });
    }

    fn notify<N: lsp_types::notification::Notification>(&self, params: N::Params)
    where
        N::Params: Serialize,
    {
        self.send(Notification::new(N::METHOD.to_owned(), params));
    }

    fn fail(&self, id: RequestId, code: ErrorCode, message: &str) {
        self.send(Response::new_err(id, code as i32, message.to_owned()));
    }

    fn send(&self, message: impl Into<Message>) {
        // Fails only if the client is gone; the loop notices that itself.
        let _ = self.connection.sender.send(message.into());
    }
}

fn parse<T: DeserializeOwned>(method: &str, params: serde_json::Value) -> Option<T> {
    serde_json::from_value(params)
        .map_err(|e| eprintln!("madrguard: ignoring malformed `{method}`: {e}"))
        .ok()
}

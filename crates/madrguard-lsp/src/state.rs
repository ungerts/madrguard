//! Open documents and the projects they belong to.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lsp_types::Uri;
use madrguard_core::config::FileMatcher;
use madrguard_core::model::AdrId;
use madrguard_core::{Config, Linter, RelPath, ResourceResults};
use madrguard_fs::display::show;
use madrguard_fs::load::{self, FsCache, Inputs};
use madrguard_fs::{FsError, current_date, project};

use crate::convert::{self, ClientFeatures, Finding};
use crate::position::PositionMap;
use crate::uri;

/// A text open in the editor.
#[derive(Debug)]
pub struct Document {
    /// The URI as the editor spells it.
    pub uri: Uri,
    /// Version of `text`.
    pub version: i32,
    /// Current text, saved or not.
    pub text: Arc<str>,
    /// Findings of the last analysis.
    pub findings: Vec<Finding>,
    /// Key of the project in [`State::projects`].
    project: PathBuf,
}

/// A project with at least one open document.
#[derive(Debug)]
enum Project {
    Ready(Box<ReadyProject>),
    /// The configuration is invalid; nothing is checked until it is fixed.
    Broken(ConfigProblem),
}

#[derive(Debug)]
struct ReadyProject {
    root: PathBuf,
    linter: Linter,
    selection: Selection,
    /// Lint targets on disk; `None` if they must be searched (again).
    files: Option<BTreeMap<RelPath, PathBuf>>,
}

/// An invalid configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigProblem {
    /// The configuration file, if known.
    pub path: Option<PathBuf>,
    /// What is wrong.
    pub message: String,
}

/// Which files are checked.
#[derive(Debug)]
enum Selection {
    /// As configured in `madrguard.toml`.
    Configured {
        include: Box<FileMatcher>,
        exclude: Box<FileMatcher>,
    },
    /// Without `madrguard.toml`, nothing says where the ADRs are, and the
    /// default `files.include` matches every Markdown file. Only numbered
    /// files such as `0001-use-rust.md` are taken for ADRs, and only in the
    /// directories of open documents.
    Numbered,
}

impl Selection {
    fn new(config: &Config, configured: bool) -> Result<Self, String> {
        if !configured {
            return Ok(Selection::Numbered);
        }
        let matcher = |patterns: &[String], key: &str| {
            FileMatcher::new(patterns, key).map_err(|e| e.to_string())
        };
        Ok(Selection::Configured {
            include: Box::new(matcher(&config.files.include, "files.include")?),
            exclude: Box::new(matcher(&config.files.exclude, "files.exclude")?),
        })
    }

    fn matches(&self, path: &RelPath) -> bool {
        match self {
            Selection::Configured { include, exclude } => {
                (include.is_empty() || include.matches(path)) && !exclude.matches(path)
            }
            Selection::Numbered => path.file_name().and_then(AdrId::from_file_name).is_some(),
        }
    }
}

/// All open documents, by path, and their projects.
#[derive(Debug, Default)]
pub struct State {
    /// Workspace folders of the editor.
    pub folders: Vec<PathBuf>,
    documents: BTreeMap<PathBuf, Document>,
    projects: BTreeMap<PathBuf, Project>,
    /// Projects to analyze.
    dirty: BTreeSet<PathBuf>,
}

impl State {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            ..Self::default()
        }
    }

    pub fn document(&self, path: &Path) -> Option<&Document> {
        self.documents.get(path)
    }

    /// The current configuration problems, without duplicates.
    pub fn config_problems(&self) -> Vec<ConfigProblem> {
        self.projects
            .values()
            .filter_map(|project| match project {
                Project::Broken(problem) => Some(problem.clone()),
                Project::Ready(_) => None,
            })
            .collect()
    }

    /// Adds a document.
    pub fn open(&mut self, path: PathBuf, uri: Uri, version: i32, text: Arc<str>) {
        let project = self.resolve(&path);
        let document = Document {
            uri,
            version,
            text,
            findings: Vec::new(),
            project: project.clone(),
        };
        self.documents.insert(path.clone(), document);
        // The file may be new on disk, too.
        self.rediscover(&path);
        self.dirty.insert(project);
    }

    /// Replaces the text of a document.
    pub fn change(&mut self, path: &Path, version: i32, text: Arc<str>) {
        if let Some(document) = self.documents.get_mut(path) {
            document.version = version;
            document.text = text;
            self.touch(path);
        }
    }

    /// Removes a document; projects without open documents are forgotten.
    pub fn close(&mut self, path: &Path) -> Option<Document> {
        let document = self.documents.remove(path)?;
        self.rediscover(path);
        self.drop_unused();
        Some(document)
    }

    /// Reacts to files changed on disk.
    pub fn files_changed(&mut self, paths: &[PathBuf]) {
        if paths.iter().any(|p| {
            p.file_name()
                .is_some_and(|name| name == project::CONFIG_FILE)
        }) {
            self.reload();
        } else {
            for path in paths {
                self.rediscover(path);
            }
        }
    }

    /// Resolves all projects again, with their configuration.
    pub fn reload(&mut self) {
        self.projects.clear();
        self.dirty.clear();
        let paths: Vec<PathBuf> = self.documents.keys().cloned().collect();
        for path in paths {
            let project = self.resolve(&path);
            if let Some(document) = self.documents.get_mut(&path) {
                document.project.clone_from(&project);
            }
            self.dirty.insert(project);
        }
    }

    /// Marks the projects that contain `path` for analysis: other documents
    /// may link to it, even from an enclosing project.
    fn touch(&mut self, path: &Path) {
        for (key, project) in &self.projects {
            if let Project::Ready(ready) = project
                && project::to_rel(&ready.root, path).is_some()
            {
                self.dirty.insert(key.clone());
            }
        }
    }

    /// Like [`touch`](Self::touch), and searches the lint targets again.
    fn rediscover(&mut self, path: &Path) {
        for (key, project) in &mut self.projects {
            if let Project::Ready(ready) = project
                && project::to_rel(&ready.root, path).is_some()
            {
                ready.files = None;
                self.dirty.insert(key.clone());
            }
        }
    }

    fn drop_unused(&mut self) {
        let used: BTreeSet<&PathBuf> = self.documents.values().map(|d| &d.project).collect();
        self.projects.retain(|key, _| used.contains(key));
        self.dirty.retain(|key| used.contains(key));
    }

    /// Finds or loads the project of a file and returns its key: the
    /// configuration file, or the root if there is none.
    fn resolve(&mut self, path: &Path) -> PathBuf {
        // The root of last resort, without configuration and repository.
        let fallback = self
            .folders
            .iter()
            .filter(|folder| project::to_rel(folder, path).is_some())
            .max_by_key(|folder| folder.components().count())
            .map(PathBuf::as_path)
            .or_else(|| path.parent())
            .unwrap_or(path)
            .to_path_buf();
        // A new file's directory may not exist yet; `load` only needs a path.
        let (key, project) = match project::load(&fallback, path, None, None) {
            Ok(found) => {
                let key = found
                    .config_path
                    .clone()
                    .unwrap_or_else(|| found.root.clone());
                (key, prepare(found))
            }
            Err(error) => {
                let problem = match error {
                    FsError::Config { path, message, .. } => ConfigProblem { path, message },
                    FsError::Path(message) | FsError::Io(message) => ConfigProblem {
                        path: None,
                        message,
                    },
                };
                let key = problem.path.clone().unwrap_or(fallback);
                (key, Project::Broken(problem))
            }
        };
        self.projects.entry(key.clone()).or_insert(project);
        key
    }

    /// Analyzes all projects marked for it and returns the paths of the
    /// documents whose findings were updated.
    pub fn analyze(&mut self, features: ClientFeatures) -> Vec<PathBuf> {
        let mut updated = Vec::new();
        for key in std::mem::take(&mut self.dirty) {
            let Some(project) = self.projects.get_mut(&key) else {
                continue;
            };
            let mut findings = match project {
                Project::Ready(ready) => check(ready, &key, &self.documents, features),
                Project::Broken(_) => BTreeMap::new(),
            };
            for (path, document) in &mut self.documents {
                if document.project == key {
                    document.findings = findings.remove(path).unwrap_or_default();
                    updated.push(path.clone());
                }
            }
        }
        updated
    }
}

fn prepare(found: project::Project) -> Project {
    let broken = |path: &Option<PathBuf>, message: String| {
        Project::Broken(ConfigProblem {
            path: path.clone(),
            message,
        })
    };
    let selection = match Selection::new(&found.config, found.config_path.is_some()) {
        Ok(selection) => selection,
        Err(message) => return broken(&found.config_path, message),
    };
    match Linter::new(found.config) {
        Ok(linter) => Project::Ready(Box::new(ReadyProject {
            root: found.root,
            linter,
            selection,
            files: None,
        })),
        Err(error) => broken(&found.config_path, error.to_string()),
    }
}

/// Checks a whole project, so that findings that depend on other files are
/// right, and returns the findings of the project's open documents.
fn check(
    project: &mut ReadyProject,
    key: &Path,
    documents: &BTreeMap<PathBuf, Document>,
    features: ClientFeatures,
) -> BTreeMap<PathBuf, Vec<Finding>> {
    let root = project.root.clone();
    let open: BTreeMap<RelPath, (&PathBuf, &Document)> = documents
        .iter()
        .filter_map(|(path, document)| Some((project::to_rel(&root, path)?, (path, document))))
        .collect();

    let files = project
        .files
        .get_or_insert_with(|| discover(&root, &project.linter, &project.selection, &open, key));
    let mut inputs = Inputs {
        files: files.clone(),
        buffers: BTreeMap::new(),
        unlocated: BTreeMap::new(),
        directories: vec![RelPath::root()],
    };
    for (rel, (path, document)) in &open {
        inputs
            .buffers
            .insert(rel.clone(), Arc::clone(&document.text));
        // A file that was never saved cannot be found on disk.
        if !inputs.files.contains_key(rel)
            && project.linter.config().files.is_adr_path(rel)
            && project.selection.matches(rel)
            && !path.exists()
        {
            inputs.files.insert(rel.clone(), (*path).clone());
        }
    }

    // Files that cannot be read are not open, and only those are reported.
    let (mut workspace, _) = load::build_workspace(&inputs);
    if let Some(today) = current_date() {
        workspace.set_today(today);
    }
    let requirements = project.linter.requirements(&workspace);
    let mut cache = FsCache::new(&root);
    load::satisfy(&mut workspace, &requirements, &inputs, &mut cache);
    // `requirements.urls` is ignored on purpose; see the crate documentation.
    let report = project
        .linter
        .check_workspace(&workspace, &ResourceResults::disabled());

    let locate = |path: &RelPath| {
        let uri = match open.get(path) {
            Some((_, document)) => document.uri.clone(),
            None => uri::from_path(&project::to_abs(&root, path))?,
        };
        Some((uri, workspace.source(path).map(|source| source.text())))
    };
    let mut found: BTreeMap<RelPath, Vec<madrguard_core::Diagnostic>> = BTreeMap::new();
    for diagnostic in report.diagnostics {
        found
            .entry(diagnostic.location.path.clone())
            .or_default()
            .push(diagnostic);
    }
    found
        .into_iter()
        .filter_map(|(rel, diagnostics)| {
            let (path, document) = open.get(&rel)?;
            let positions = PositionMap::new(&document.text, features.encoding);
            let findings = diagnostics
                .into_iter()
                .map(|d| convert::finding(d, &positions, features, locate))
                .collect();
            Some(((*path).clone(), findings))
        })
        .collect()
}

/// Searches the lint targets on disk.
fn discover(
    root: &Path,
    linter: &Linter,
    selection: &Selection,
    open: &BTreeMap<RelPath, (&PathBuf, &Document)>,
    key: &Path,
) -> BTreeMap<RelPath, PathBuf> {
    let directories: BTreeSet<PathBuf> = match selection {
        Selection::Configured { .. } => BTreeSet::from([root.to_path_buf()]),
        Selection::Numbered => open
            .iter()
            .filter(|(rel, (_, document))| document.project == key && selection.matches(rel))
            .filter_map(|(_, (path, _))| path.parent().map(Path::to_path_buf))
            .filter(|dir| dir.is_dir())
            .collect(),
    };
    let directories: Vec<PathBuf> = directories.into_iter().collect();
    match load::discover(root, &directories, linter.config()) {
        Ok(inputs) => inputs
            .files
            .into_iter()
            .filter(|(path, _)| selection.matches(path))
            .collect(),
        Err(error) => {
            eprintln!("madrguard: cannot search `{}`: {error}", show(root));
            BTreeMap::new()
        }
    }
}

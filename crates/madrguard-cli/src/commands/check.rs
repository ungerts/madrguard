//! `check`, in phases that differ in their side effects:
//!
//! 1. [`resolve`] validates the invocation and reads the input. It changes
//!    nothing, so every error up to here leaves the disk as it was.
//! 2. [`execute`] applies fixes and analyzes, with network access if enabled.
//! 3. [`publish`] writes the report and explains the result on stderr.
//!
//! [`Outcome::exit_code`] maps the result to the exit code.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use madrguard_core::config::LinksConfig;
use madrguard_core::{
    Analysis, CalendarDate, Linter, RelPath, ResourceResults, Severity, Workspace,
};
use madrguard_fs::current_date;
use madrguard_fs::display::{config_error, on_one_line, show};
use madrguard_fs::load::{self, Inputs};
use madrguard_fs::project::{self, Project};

use crate::cli::{CheckArgs, CheckFormat};
use crate::fix::Fixes;
use crate::network::UrlChecker;
use crate::render::{self, RenderContext};
use crate::{CliError, exit, exit_code, output, selection};

/// Runs `check`.
pub(crate) fn run<C: UrlChecker>(
    args: &CheckArgs,
    cwd: &Path,
    make_checker: &dyn Fn(LinksConfig) -> C,
) -> Result<u8, CliError> {
    let mut request = resolve(args, cwd, io::stdin())?;
    let outcome = execute(&mut request, make_checker)?;
    publish(&request, &outcome)?;
    Ok(outcome.exit_code(request.fail_on()))
}

/// A resolved and validated invocation: what to check, and how.
#[derive(Debug)]
struct Request {
    cwd: PathBuf,
    project: Project,
    /// Holds the effective configuration.
    linter: Linter,
    /// Absolute path arguments; empty for stdin.
    paths: Vec<PathBuf>,
    /// What `paths` or stdin contain. Fixes keep them up to date.
    inputs: Inputs,
    today: Option<CalendarDate>,
    fix: bool,
    format: CheckFormat,
    /// Whether `--no-check-links` turned the link checks off.
    no_check_links: bool,
    /// Absolute path of the report file; `None` for stdout.
    output_file: Option<PathBuf>,
    /// Whether `output_file` may be overwritten.
    force: bool,
    quiet: bool,
    verbose: bool,
}

impl Request {
    fn fail_on(&self) -> Severity {
        self.linter.config().lint.fail_on
    }
}

/// Turns the arguments into a request, or rejects them. Reads `stdin` only if
/// it is to be checked, and after validating everything except the output file.
fn resolve(args: &CheckArgs, cwd: &Path, stdin: impl Read) -> Result<Request, CliError> {
    reject_contradictions(args)?;
    let stdin_path = args
        .stdin_filename
        .as_ref()
        .map(|name| match args.root.as_deref() {
            // The result must not depend on the current directory.
            Some(root) => project::absolute(&project::absolute(cwd, root), name),
            None => project::absolute(cwd, name),
        });
    let (project, paths) = locate(args, cwd, stdin_path.as_deref())?;
    let linter = configure(args, &project)?;
    if args.verbose {
        // Before anything else can fail, and on stderr for every format. Unlike
        // `eprintln!`, it does not panic if nobody reads stderr: these lines are
        // no reason to lose the report.
        let context = describe_context(&project, &linter) + "\n";
        let _ = io::stderr().write_all(context.as_bytes());
    }

    let mut inputs = load::discover(&project.root, &paths, linter.config())?;
    if uses_stdin(args) {
        read_document(stdin, stdin_path.as_deref(), args, &project, &mut inputs)?;
    }
    require_inputs(args, &project, &inputs)?;

    let output_file = args.output_file().map(|p| project::absolute(cwd, p));
    if let Some(target) = &output_file {
        output::reject_input_as_target(target, &project, &inputs, &linter)?;
        output::check_target(target, args.force)?;
    }
    Ok(Request {
        cwd: cwd.to_path_buf(),
        project,
        linter,
        paths,
        inputs,
        today: args.today.or_else(current_date),
        fix: args.fix,
        format: args.format,
        no_check_links: args.link_checks() == Some(false),
        output_file,
        force: args.force,
        quiet: args.quiet,
        verbose: args.verbose,
    })
}

fn uses_stdin(args: &CheckArgs) -> bool {
    args.paths.iter().any(|p| p.as_os_str() == "-")
}

/// Rejects combinations of arguments that `clap` cannot express.
fn reject_contradictions(args: &CheckArgs) -> Result<(), CliError> {
    let uses_stdin = uses_stdin(args);
    if uses_stdin && args.paths.len() > 1 {
        return Err(stdin_usage(
            "`-` (stdin) cannot be combined with other paths",
        ));
    }
    if uses_stdin && args.fix {
        return Err(stdin_usage("--fix cannot be used with stdin"));
    }
    if args.stdin_filename.is_some() && !uses_stdin {
        return Err(stdin_usage("--stdin-filename requires `-` as path"));
    }
    // clap rejects `--force` without `--output`.
    if args.force && args.output_file().is_none() {
        return Err(CliError::Usage(
            "--force cannot be used with `--output -`, which means stdout; for a file named `-`, \
             pass `--output ./-`"
                .into(),
        ));
    }
    Ok(())
}

/// The error for a wrong use of stdin, with the hint that `clap` adds to its own
/// errors.
fn stdin_usage(message: &str) -> CliError {
    CliError::Usage(format!(
        "{message}\n\nFor more information, try 'madrguard check --help'."
    ))
}

/// Finds the one project to which all paths have to belong, and returns the
/// absolute paths; none for stdin.
fn locate(
    args: &CheckArgs,
    cwd: &Path,
    stdin_path: Option<&Path>,
) -> Result<(Project, Vec<PathBuf>), CliError> {
    let (config, root) = (args.config.as_deref(), args.root.as_deref());
    if uses_stdin(args) {
        let start = stdin_path.unwrap_or(cwd);
        Ok((project::load(cwd, start, config, root)?, Vec::new()))
    } else {
        Ok(project::load_shared(cwd, &args.paths, config, root)?)
    }
}

/// Applies the options to the configuration of the project and validates it.
fn configure(args: &CheckArgs, project: &Project) -> Result<Linter, CliError> {
    // Explicit CLI overrides have the highest precedence.
    let mut config = project.config.clone();
    if let Some(select) = &args.select {
        config.lint.select.clone_from(select);
    }
    config.lint.ignore.extend(args.ignore.iter().cloned());
    if let Some(fail_on) = args.fail_on {
        config.lint.fail_on = fail_on.into();
    }
    if let Some(network) = args.link_checks() {
        config.links.network = network;
    }
    let linter = Linter::new(config)
        .map_err(|e| CliError::Config(config_error(&selection::name_option(e))))?;
    // Part of validating the configuration, so before any input is read.
    selection::require_active_rule(args, project, &linter)?;
    Ok(linter)
}

/// What decides which checks a run performs, for `--verbose`.
fn describe_context(project: &Project, linter: &Linter) -> String {
    let configuration = project.config_path.as_ref().map_or_else(
        || "built-in defaults".to_owned(),
        |path| format!("`{}`", show(path)),
    );
    let rules = linter.rules();
    let links = if !linter.config().links.network {
        "not checked"
    } else if rules.iter().any(|(rule, _)| rule.meta.requires_network) {
        "checked"
    } else {
        "not checked (enabled, but the rule that checks them is not active)"
    };
    format!(
        "Project root: `{}`\nConfiguration: {configuration}\nActive rules: {}\n\
         External links: {links}",
        show(&project.root),
        rules.len()
    )
}

/// Adds the document from stdin to the inputs.
fn read_document(
    mut stdin: impl Read,
    path: Option<&Path>,
    args: &CheckArgs,
    project: &Project,
    inputs: &mut Inputs,
) -> Result<(), CliError> {
    let logical = path.map(|path| {
        project::to_rel(&project.root, path).ok_or_else(|| match args.root {
            None if !project::is_below(&project.root, path) => {
                stdin_usage("--stdin-filename lies outside the project root")
            }
            _ => stdin_usage(&project::no_rel_path(path, &project.root).to_string()),
        })
    });
    let logical = logical.transpose()?;
    let mut text = String::new();
    stdin
        .read_to_string(&mut text)
        .map_err(|e| CliError::Io(format!("cannot read stdin: {e}")))?;
    if let Some(logical) = logical {
        let path = project::to_abs(&project.root, &logical);
        inputs.files.insert(logical.clone(), path);
        inputs.buffers.insert(logical, text.into());
    } else {
        // Only a label: the extension states the format, MADR.
        let label = RelPath::new("stdin.md").map_err(|e| CliError::Usage(e.to_string()))?;
        inputs.unlocated.insert(label, text.into());
    }
    Ok(())
}

/// Rejects a run without any document, unless `--allow-empty` is given.
fn require_inputs(args: &CheckArgs, project: &Project, inputs: &Inputs) -> Result<(), CliError> {
    if !inputs.files.is_empty() || !inputs.unlocated.is_empty() {
        return Ok(());
    }
    // Checking nothing must not look like a passing check, for example
    // when `files.include` does not match the given directory.
    if !args.allow_empty {
        let config = project.config_path.as_ref().map_or_else(
            || "built-in defaults".to_owned(),
            |p| format!("`{}`", show(p)),
        );
        return Err(CliError::Usage(format!(
            "no ADR files found to check (project root `{}`, configuration {config}); \
             check the paths, `files.include` and `files.formats`, or pass --allow-empty",
            show(&project.root)
        )));
    }
    if !args.quiet {
        eprintln!("warning: no ADR files found to check");
    }
    Ok(())
}

/// What a run found and changed.
#[derive(Debug)]
struct Outcome {
    /// The documents as finally analyzed.
    workspace: Workspace,
    analysis: Analysis,
    fixes: Fixes,
}

impl Outcome {
    fn exit_code(&self, fail_on: Severity) -> u8 {
        if self.fixes.failed() > 0 {
            exit::ERROR
        } else {
            exit_code(&self.analysis, fail_on)
        }
    }
}

/// Applies fixes, if requested, and analyzes the documents.
fn execute<C: UrlChecker>(
    request: &mut Request,
    make_checker: &dyn Fn(LinksConfig) -> C,
) -> Result<Outcome, CliError> {
    let (root, linter) = (&request.project.root, &request.linter);
    let config = linter.config();
    let checker = make_checker(config.links.clone());
    // The network is only consulted in the final analysis.
    let mut fixes = Fixes::new(root);
    if request.fix {
        let analyze = |inputs: &Inputs| {
            let (workspace, analysis) =
                analyze::<C>(linter, root, inputs, request.today, None, true);
            (workspace, analysis.report)
        };
        let rediscover = || load::discover(root, &request.paths, config);
        fixes
            .apply_all(&mut request.inputs, analyze, rediscover)
            .map_err(|e| CliError::from(e).after_fixes(&fixes))?;
    }
    let (workspace, analysis) = analyze(
        linter,
        root,
        &request.inputs,
        request.today,
        Some(&checker),
        request.quiet,
    );
    fixes.record_not_analyzed(&analysis.report);
    Ok(Outcome {
        workspace,
        analysis,
        fixes,
    })
}

fn analyze<C: UrlChecker>(
    linter: &Linter,
    root: &Path,
    inputs: &Inputs,
    today: Option<CalendarDate>,
    checker: Option<&C>,
    quiet: bool,
) -> (Workspace, Analysis) {
    let (mut workspace, failures) = load::build_workspace(inputs);
    if let Some(today) = today {
        workspace.set_today(today);
    }
    let requirements = linter.requirements(&workspace);
    let mut fs_cache = load::FsCache::new(root);
    load::satisfy(&mut workspace, &requirements, inputs, &mut fs_cache);

    let resources = match checker {
        Some(checker) if linter.config().links.network => {
            let urls: Vec<String> = requirements.urls.iter().cloned().collect();
            if !quiet && !urls.is_empty() {
                eprintln!(
                    "Checking {} external link{}...",
                    urls.len(),
                    if urls.len() == 1 { "" } else { "s" }
                );
            }
            checker.check(&urls)
        }
        _ => ResourceResults::disabled(),
    };
    let mut analysis = linter.analyze(&workspace, &resources);
    analysis.report.failures.extend(failures);
    analysis.report.normalize();
    (workspace, analysis)
}

/// Writes the report, and to stderr what the report cannot express.
fn publish(request: &Request, outcome: &Outcome) -> Result<(), CliError> {
    let Outcome {
        workspace,
        analysis,
        fixes,
    } = outcome;
    let report = &analysis.report;
    let project_dir = project::dir_in_repository(&request.project.root);
    let ctx = RenderContext {
        root: &request.project.root,
        project_dir: project_dir.as_ref(),
        cwd: &request.cwd,
        workspace,
        fail_on: request.fail_on(),
        quiet: request.quiet,
        verbose: request.verbose,
        fixes_applied: fixes.applied(),
        fixes_failed: fixes.failed() > 0,
        all_skipped: analysis.all_skipped(),
    };
    let text = render::renderer(request.format).render(report, &ctx);
    let written = match &request.output_file {
        Some(target) => output::write(target, &text, request.force),
        None => output::write_stdout(&text),
    };
    if request.fix {
        written.map_err(|e| e.after_fixes(fixes))?;
    } else {
        written?;
    }

    if !render::contains_failures(request.format) {
        // Do not let them go unnoticed.
        for failure in &report.failures {
            let message = on_one_line(&failure.message);
            match &failure.path {
                Some(path) => eprintln!("error: {}: {message}", ctx.shown_path(path)),
                None => eprintln!("error: {message}"),
            }
        }
    }
    if analysis.all_skipped() {
        // On stderr for every format: not all of them contain skipped checks.
        eprintln!(
            "error: {}",
            explain_all_skipped(analysis, request.no_check_links)
        );
    }
    if outcome.exit_code(request.fail_on()) == exit::ERROR
        && (fixes.failed() > 0 || fixes.applied() > 0)
    {
        // On stderr for every format: none of them names the changed files.
        let cause = explain_incomplete_fixes(fixes, report.failures.len());
        eprintln!("error: {}", fixes.append_to(&cause));
    }
    Ok(())
}

/// Why a run with `--fix` failed although its report was written.
fn explain_incomplete_fixes(fixes: &Fixes, not_analyzed: usize) -> String {
    match (fixes.failed(), not_analyzed) {
        (0, 0) => "nothing could be checked after fixing".to_owned(),
        (0, 1) => "1 input could not be analyzed".to_owned(),
        (0, n) => format!("{n} inputs could not be analyzed"),
        (1, _) => "1 file could not be fixed".to_owned(),
        (n, _) => format!("{n} files could not be fixed"),
    }
}

/// Names the rules that could not be applied and what they lack.
fn explain_all_skipped(analysis: &Analysis, no_check_links: bool) -> String {
    let mut causes = Vec::new();
    let skipped = &analysis.report.skipped;
    if let Some(first) = skipped.first() {
        let rules: BTreeSet<&str> = skipped.iter().map(|s| s.rule_id.as_str()).collect();
        let reasons: BTreeSet<&str> = skipped.iter().map(|s| s.reason.as_str()).collect();
        let more = match reasons.len() - 1 {
            0 => String::new(),
            1 => ", and 1 more reason".to_owned(),
            n => format!(", and {n} more reasons"),
        };
        let reason = on_one_line(&first.reason);
        causes.push(format!("{} skipped ({reason}{more})", join(rules)));
    }
    if !analysis.unvalidated.is_empty() {
        let reason = if no_check_links {
            "link checks are turned off by --no-check-links; pass --check-links instead to \
             enable them"
        } else {
            "link checks are off; enable them with --check-links or `links.network = true`"
        };
        causes.push(format!(
            "{} skipped ({reason})",
            join(analysis.unvalidated.iter().map(|r| r.meta.id))
        ));
    }
    format!(
        "no applicable check could be performed: {}",
        causes.join("; ")
    )
}

fn join<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    ids.into_iter().collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use clap::{Parser, ValueEnum};
    use tempfile::TempDir;

    use super::*;
    use crate::cli::{Cli, Command};

    const VALID: &str = "# Use X\n\n## Context and Problem Statement\n\nWhich one?\n\n\
        ## Considered Options\n\n* X\n* Y\n\n## Decision Outcome\n\n\
        Chosen option: \"X\", because it is fast.\n";
    /// One finding of MG402, which has a fix.
    const TRAILING_SPACE: &str = "# Use X   \n";

    /// Stands for an input or a network that the run must not touch.
    struct Untouchable;

    impl Read for Untouchable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("stdin was read")
        }
    }

    impl UrlChecker for Untouchable {
        fn check(&self, _: &[String]) -> ResourceResults {
            panic!("the network was used")
        }
    }

    fn project(files: &[(&str, &str)]) -> TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir(dir.path().join(".git")).expect("git marker");
        for (name, text) in files {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("directory");
            fs::write(path, text).expect("write");
        }
        dir
    }

    fn args(line: &str) -> CheckArgs {
        let words = ["madrguard", "check"].into_iter().chain(line.split(' '));
        match Cli::try_parse_from(words).expect("valid syntax").command {
            Command::Check(args) => args,
            other => panic!("not `check`: {other:?}"),
        }
    }

    fn request(dir: &TempDir, line: &str) -> Request {
        resolve(&args(line), dir.path(), Untouchable).expect("valid request")
    }

    fn outcome(dir: &TempDir, line: &str) -> (Request, Outcome) {
        let mut request = request(dir, line);
        let outcome = execute(&mut request, &|_| Untouchable).expect("outcome");
        (request, outcome)
    }

    fn code(dir: &TempDir, line: &str) -> u8 {
        let (request, outcome) = outcome(dir, line);
        outcome.exit_code(request.fail_on())
    }

    /// All files with their content.
    fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(dir).expect("directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                found.extend(contents(&path));
            } else {
                let content = fs::read(&path).expect("read");
                found.insert(path, content);
            }
        }
        found
    }

    #[test]
    fn invalid_invocations_are_rejected_without_side_effects() {
        let dir = project(&[
            ("adr/0001-x.md", TRAILING_SPACE),
            ("empty/readme.txt", ""),
            ("other/madrguard.toml", ""),
            ("other/0001-x.md", VALID),
            ("broken.toml", "[lint]\nselect = 1\n"),
            ("report.json", "old"),
        ]);
        let before = contents(dir.path());
        let usage = [
            ("- adr", "`-` (stdin) cannot be combined with other paths"),
            ("- --fix", "--fix cannot be used with stdin"),
            (
                "adr --stdin-filename adr/0002-y.md",
                "--stdin-filename requires `-` as path",
            ),
            (
                "- --stdin-filename ../x.md",
                "--stdin-filename lies outside the project root",
            ),
            ("missing --fix", "missing"),
            ("adr other --fix", "--config"),
            ("adr --fix --ignore MG", "no rule is active"),
            ("empty --fix", "no ADR files found to check"),
            ("adr --fix -o report.json", "already exists"),
            ("adr --fix -o adr", "is a directory"),
            (
                "adr --fix --force -o adr/0001-x.md",
                "is one of the checked documents",
            ),
            ("adr --fix --force -o -", "--force cannot be used with"),
            ("- --force --output=-", "--force cannot be used with"),
        ];
        for (line, expected) in usage {
            match resolve(&args(line), dir.path(), Untouchable) {
                Err(CliError::Usage(message)) => {
                    assert!(message.contains(expected), "{line}: {message}");
                }
                other => panic!("{line}: {other:?}"),
            }
        }
        for line in ["adr --fix --select MG999", "- --config broken.toml"] {
            let result = resolve(&args(line), dir.path(), Untouchable);
            assert!(matches!(result, Err(CliError::Config(_))), "{line}");
        }
        assert_eq!(contents(dir.path()), before);
    }

    #[test]
    fn options_take_precedence_over_the_configuration() {
        let dir = project(&[
            ("adr/0001-x.md", VALID),
            (
                "madrguard.toml",
                "[lint]\nselect = [\"MG1\"]\nignore = [\"MG101\"]\nfail_on = \"error\"\n",
            ),
        ]);
        let unchanged = request(&dir, "adr");
        let config = unchanged.linter.config();
        assert_eq!(config.lint.select, ["MG1"]);
        assert_eq!(config.lint.ignore, ["MG101"]);
        assert_eq!(unchanged.fail_on(), Severity::Error);
        assert!(!config.links.network);

        let changed = request(
            &dir,
            "adr --select MG4 --ignore MG401 --fail-on info --check-links",
        );
        let config = changed.linter.config();
        assert_eq!(config.lint.select, ["MG4"]);
        assert_eq!(config.lint.ignore, ["MG101", "MG401"]);
        assert_eq!(changed.fail_on(), Severity::Info);
        assert!(config.links.network);
    }

    #[test]
    fn the_context_describes_the_effective_configuration() {
        let dir = project(&[
            ("adr/0001-x.md", VALID),
            ("network.toml", "[links]\nnetwork = true\n"),
        ]);
        let inactive = "not checked (enabled, but the rule that checks them is not active)";
        for (options, rules, links) in [
            ("--select MG101,MG305", 2, "not checked"),
            ("--select MG101,MG305 --check-links", 2, "checked"),
            ("--select MG101 --check-links", 1, inactive),
            (
                "--select MG101,MG305 --ignore MG305 --check-links",
                1,
                inactive,
            ),
            ("--select MG101,MG305 --config network.toml", 2, "checked"),
            (
                "--select MG305 --config network.toml --no-check-links",
                1,
                "not checked",
            ),
            // Counted although no YADR document can be checked.
            ("--select MG101,yadr-syntax", 2, "not checked"),
        ] {
            let request = request(&dir, &format!("adr {options}"));
            let context = describe_context(&request.project, &request.linter);
            let expected = format!("\nActive rules: {rules}\nExternal links: {links}");
            assert!(context.ends_with(&expected), "{options}: {context}");
        }
    }

    #[test]
    fn paths_in_the_context_cannot_start_a_line() {
        let project = Project {
            root: PathBuf::from("a\n::error::b"),
            config: madrguard_core::Config::default(),
            config_path: Some(PathBuf::from("c\r\u{1b}\u{85}é.toml")),
        };
        let linter = Linter::new(project.config.clone()).expect("valid");
        let context = describe_context(&project, &linter);
        let paths: Vec<&str> = context.lines().take(2).collect();
        assert_eq!(
            paths,
            [
                r"Project root: `a\n::error::b`",
                r"Configuration: `c\r\u{1b}\u{85}é.toml`"
            ]
        );
        assert_eq!(context.lines().count(), 4);
    }

    #[test]
    fn the_last_link_check_option_overrides_the_configuration() {
        let dir = project(&[
            ("adr/0001-x.md", VALID),
            ("unset.toml", ""),
            ("false.toml", "[links]\nnetwork = false\n"),
            ("true.toml", "[links]\nnetwork = true\n"),
        ]);
        for (options, expected) in [
            ("", None),
            (" --check-links", Some(true)),
            (" --no-check-links", Some(false)),
            (" --check-links --no-check-links", Some(false)),
            (" --no-check-links --check-links", Some(true)),
            (" --check-links --no-check-links --check-links", Some(true)),
            (
                " --no-check-links --check-links --no-check-links",
                Some(false),
            ),
        ] {
            assert_eq!(args(&format!("adr{options}")).link_checks(), expected);
            for (config, configured) in [("unset", false), ("false", false), ("true", true)] {
                let line = format!("adr --config {config}.toml{options}");
                let network = request(&dir, &line).linter.config().links.network;
                assert_eq!(network, expected.unwrap_or(configured), "{line}");
            }
        }
    }

    #[test]
    fn repeating_a_link_check_option_stays_an_error() {
        for option in ["--check-links", "--no-check-links"] {
            let result = Cli::try_parse_from(["madrguard", "check", "adr", option, option]);
            let kind = result.expect_err(option).kind();
            assert_eq!(kind, clap::error::ErrorKind::ArgumentConflict, "{option}");
        }
    }

    #[test]
    fn quiet_and_verbose_exclude_each_other() {
        for line in [
            "adr -q -v",
            "adr -v -q",
            "adr -qv",
            "adr -vq",
            "adr --quiet --verbose",
            "adr --verbose --quiet",
            "adr -q --verbose",
            "--verbose adr -q",
            "- -q -v",
            "adr -v -q -o report.json",
        ] {
            let words = ["madrguard", "check"].into_iter().chain(line.split(' '));
            let error = Cli::try_parse_from(words).expect_err(line);
            assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
            let message = error.to_string();
            for option in ["'--quiet'", "'--verbose'"] {
                assert!(message.contains(option), "{line}: {message}");
            }
        }
        assert!(args("adr -q").quiet && args("adr -v").verbose);
    }

    #[test]
    fn paths_are_resolved_against_the_current_directory() {
        let dir = project(&[("adr/0001-x.md", VALID)]);
        let request = request(&dir, "adr/0001-x.md -o report.json");
        assert_eq!(request.paths, [dir.path().join("adr").join("0001-x.md")]);
        assert_eq!(request.output_file, Some(dir.path().join("report.json")));
        assert_eq!(request.inputs.files.len(), 1);
    }

    #[test]
    fn only_a_plain_dash_means_stdout_as_output() {
        let dir = project(&[("adr/0001-x.md", VALID)]);
        for option in ["-o -", "-o-", "--output -", "--output=-"] {
            let request = request(&dir, &format!("adr {option}"));
            assert_eq!(request.output_file, None, "{option}");
        }
        for option in ["-o ./-", "-o adr/../-", "--output=-/"] {
            let request = request(&dir, &format!("adr {option}"));
            assert_eq!(request.output_file, Some(dir.path().join("-")), "{option}");
        }
    }

    #[test]
    fn stdin_is_located_only_with_a_name() {
        let dir = project(&[("shop/adr/0001-x.md", VALID)]);
        let resolve = |line| resolve(&args(line), dir.path(), "# Y".as_bytes()).expect("request");

        let unnamed = resolve("-").inputs;
        let labels: Vec<&str> = unnamed.unlocated.keys().map(RelPath::as_str).collect();
        assert_eq!(labels, ["stdin.md"]);
        assert!(unnamed.files.is_empty() && unnamed.buffers.is_empty());

        // With `--root`, the name refers to the root.
        for (line, expected) in [
            (
                "- --stdin-filename shop/adr/0002-y.md",
                "shop/adr/0002-y.md",
            ),
            (
                "- --root shop --stdin-filename adr/0002-y.md",
                "adr/0002-y.md",
            ),
        ] {
            let named = resolve(line).inputs;
            let texts: Vec<_> = named
                .buffers
                .iter()
                .map(|(path, text)| (path.as_str(), &**text))
                .collect();
            assert_eq!(texts, [(expected, "# Y")], "{line}");
            assert!(named.files.keys().eq(named.buffers.keys()), "{line}");
            assert!(named.unlocated.is_empty(), "{line}");
        }
    }

    #[test]
    fn unreadable_stdin_is_an_io_error() {
        let dir = project(&[]);
        let result = resolve(&args("-"), dir.path(), &b"\xff"[..]);
        assert!(matches!(result, Err(CliError::Io(m)) if m.starts_with("cannot read stdin: ")));
    }

    #[test]
    fn results_are_mapped_to_exit_codes() {
        let dir = project(&[
            ("adr/0001-x.md", VALID),
            ("findings/0001-x.md", TRAILING_SPACE),
            ("empty/readme.txt", ""),
        ]);
        fs::create_dir(dir.path().join("unreadable")).expect("directory");
        fs::write(dir.path().join("unreadable/0001-x.md"), b"# \xff").expect("write");
        for (line, expected) in [
            ("adr", exit::SUCCESS),
            ("empty --allow-empty", exit::SUCCESS),
            ("findings --select MG402", exit::VIOLATIONS),
            ("findings --select MG402 --fail-on error", exit::SUCCESS),
            // The listing of the directory is unknown, so nothing is judged.
            ("adr/0001-x.md --select MG503", exit::ERROR),
            ("adr/0001-x.md --select MG503,MG101", exit::SUCCESS),
            // Takes precedence over findings.
            ("findings unreadable --select MG402", exit::ERROR),
        ] {
            assert_eq!(code(&dir, line), expected, "{line}");
        }
    }

    #[test]
    fn a_fix_that_cannot_be_written_is_an_error() {
        let dir = project(&[("adr/0001-x.md", TRAILING_SPACE)]);
        let document = dir.path().join("adr/0001-x.md");
        let link = dir.path().join("link.txt");
        fs::hard_link(&document, &link).expect("hard link");
        let line = "adr --fix --select MG402 --fail-on error";
        let (request, result) = outcome(&dir, line);
        assert_eq!((result.fixes.applied(), result.fixes.failed()), (0, 1));
        // Without the failure, the finding would not reach the threshold.
        assert_eq!(result.exit_code(request.fail_on()), exit::ERROR);

        fs::remove_file(link).expect("remove");
        let (request, result) = outcome(&dir, line);
        assert_eq!((result.fixes.applied(), result.fixes.failed()), (1, 0));
        assert_eq!(result.exit_code(request.fail_on()), exit::SUCCESS);
        // The outcome describes the fixed document.
        assert_eq!(result.analysis.report.diagnostics.len(), 0);
        assert_eq!(fs::read_to_string(document).expect("read"), "# Use X\n");
    }

    #[test]
    fn an_error_while_files_are_discovered_again_names_the_fixes() {
        let dir = project(&[("adr/0001-x.md", TRAILING_SPACE)]);
        let mut request = request(&dir, "adr --fix --select MG402");
        // As if the directory had disappeared after it was read.
        request.paths = vec![dir.path().join("gone")];
        let error = execute(&mut request, &|_| Untouchable).expect_err("no such directory");
        let message = error.to_string();
        let (error, files) = message.split_once(":\n").expect("a list of files");
        assert!(error.contains("gone"), "{message}");
        assert!(error.ends_with("; 1 fix was already applied"), "{message}");
        assert!(
            files.contains("fixed: ") && files.contains("0001-x.md"),
            "{message}"
        );
    }

    #[test]
    fn formats_state_whether_they_contain_failures() {
        let dir = project(&[]);
        fs::create_dir(dir.path().join("adr")).expect("directory");
        fs::write(dir.path().join("adr/0001-x.md"), b"# \xff").expect("write");
        let (request, outcome) = outcome(&dir, "adr");
        let message = &outcome.analysis.report.failures[0].message;
        let project_dir = project::dir_in_repository(&request.project.root);
        let ctx = RenderContext {
            root: &request.project.root,
            project_dir: project_dir.as_ref(),
            cwd: &request.cwd,
            workspace: &outcome.workspace,
            fail_on: request.fail_on(),
            quiet: false,
            verbose: false,
            fixes_applied: 0,
            fixes_failed: false,
            all_skipped: false,
        };
        for &format in CheckFormat::value_variants() {
            let text = render::renderer(format).render(&outcome.analysis.report, &ctx);
            assert_eq!(
                text.contains(message.as_str()),
                render::contains_failures(format),
                "{format:?}: {text}"
            );
        }
    }
}

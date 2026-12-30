//! Tests of the help, of `--version` and of the values that the help lists.

use assert_cmd::Command as Process;
use clap::{CommandFactory, Parser};
use madrguard_cli::cli::{Cli, Command};
use madrguard_core::Severity;

/// The names of all subcommands, except clap's own `help`.
fn commands() -> Vec<String> {
    let cli = Cli::command();
    cli.get_subcommands()
        .map(|command| command.get_name().to_owned())
        .collect()
}

/// The help as plain text. It is rendered here instead of by the program, so
/// that it depends neither on the terminal nor on the name of the executable,
/// which is `madrguard.exe` on Windows.
fn help(arguments: &[&str]) -> String {
    let words = ["madrguard"].iter().chain(arguments);
    let help = Cli::command()
        .term_width(100)
        .try_get_matches_from(words)
        .expect_err("help ends the parsing");
    assert_eq!(help.exit_code(), 0, "{arguments:?}");
    // clap pads the empty line before `[default: ...]` with spaces.
    let text = help.render().to_string();
    text.lines()
        .map(|l| l.trim_end().to_owned() + "\n")
        .collect()
}

#[test]
fn help_of_all_commands() {
    insta::assert_snapshot!("madrguard_short", help(&["-h"]));
    insta::assert_snapshot!("madrguard_long", help(&["--help"]));
    for command in commands() {
        insta::assert_snapshot!(format!("{command}_short"), help(&[&command, "-h"]));
        insta::assert_snapshot!(format!("{command}_long"), help(&[&command, "--help"]));
    }
}

#[test]
fn version_names_the_program_everywhere() {
    let expected = format!("madrguard {}\n", env!("CARGO_PKG_VERSION"));
    for command in std::iter::once(None).chain(commands().into_iter().map(Some)) {
        for option in ["--version", "-V"] {
            Process::cargo_bin("madrguard")
                .expect("binary")
                .args(command.as_deref())
                .arg(option)
                .assert()
                .code(0)
                .stderr("")
                .stdout(expected.clone());
        }
    }
}

fn fail_on(value: &str) -> Result<Option<Severity>, clap::Error> {
    match Cli::try_parse_from(["madrguard", "check", "adr", "--fail-on", value])?.command {
        Command::Check(args) => Ok(args.fail_on.map(Severity::from)),
        other => panic!("not `check`: {other:?}"),
    }
}

#[test]
fn fail_on_accepts_every_spelling_of_a_severity() {
    for (severity, spellings) in [
        (Severity::Error, &["error", "ERROR", "Error"][..]),
        (
            Severity::Warning,
            &["warning", "WARNING", "Warning", "warn", "WARN", "wArn"],
        ),
        (Severity::Info, &["info", "INFO", "Info"]),
    ] {
        for value in spellings {
            assert_eq!(fail_on(value).expect(value), Some(severity), "{value}");
        }
    }
}

#[test]
fn fail_on_rejects_other_values_and_lists_the_valid_ones() {
    for value in ["", " warning", "warn ", "warnings", "err", "hint", "0"] {
        let error = fail_on(value).expect_err(value);
        assert_eq!(error.exit_code(), 2, "{value:?}");
        let message = error.render().to_string();
        assert!(message.contains("--fail-on"), "{message}");
        assert!(message.contains("error, warning, info"), "{message}");
    }
}

#[test]
fn aliases_and_short_options_mean_the_same_as_the_long_spelling() {
    let parse = |line: &str| {
        let words = ["madrguard"].into_iter().chain(line.split(' '));
        format!("{:?}", Cli::try_parse_from(words).expect(line))
    };
    for (other, long) in [
        (
            "check adr --format github",
            "check adr --format github-actions",
        ),
        ("check adr --fail-on warn", "check adr --fail-on warning"),
        ("check adr -f sarif", "check adr --format sarif"),
        ("check adr -o report", "check adr --output report"),
        ("check adr -q", "check adr --quiet"),
        ("check adr -v", "check adr --verbose"),
        ("rules -f json", "rules --format json"),
    ] {
        assert_eq!(parse(other), parse(long), "{other}");
    }
}

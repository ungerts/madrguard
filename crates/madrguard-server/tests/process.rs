//! Tests of the `madrguard-server` program as a process.

use std::fs;
use std::path::Path;

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

#[expect(
    clippy::disallowed_methods,
    reason = "the tests write the configuration files that the program reads"
)]
fn directory(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    for (path, content) in files {
        fs::write(dir.path().join(path), content).expect("write");
    }
    dir
}

fn server(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("madrguard-server").expect("binary");
    cmd.current_dir(dir);
    // A service that starts although it should refuse must not block the tests.
    cmd.timeout(std::time::Duration::from_secs(60));
    cmd
}

#[test]
fn web_service_answers_requests() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Child, Command, Stdio};

    struct KillOnDrop(Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = directory(&[("server.toml", "[server]\nlisten = \"127.0.0.1:0\"\n")]);
    let mut child = KillOnDrop(
        Command::new(assert_cmd::cargo::cargo_bin!("madrguard-server"))
            .current_dir(dir.path())
            .args(["--config", "server.toml"])
            .stderr(Stdio::piped())
            .spawn()
            .expect("start"),
    );
    let mut lines = BufReader::new(child.0.stderr.take().expect("stderr")).lines();
    let address = lines
        .by_ref()
        .map(|line| line.expect("line"))
        .find_map(|line| Some(line.split_once("listening on http://")?.1.to_owned()))
        .expect("address");
    let warning = lines.next().expect("warning").expect("line");
    assert!(warning.contains("authentication is disabled"), "{warning}");

    let mut stream = TcpStream::connect(address).expect("connect");
    stream
        .write_all(b"GET /rules/MG101 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .expect("write");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.contains("\"name\":\"missing-title\""));
}

#[test]
fn web_service_refuses_unsafe_and_invalid_configuration() {
    let dir = directory(&[
        ("open.toml", "[server]\nlisten = \"0.0.0.0:0\"\n"),
        ("invalid.toml", "[servr]\n"),
    ]);
    for (config, message) in [
        ("open.toml", "without authentication"),
        ("invalid.toml", "servr"),
        ("missing.toml", "cannot read"),
    ] {
        server(dir.path())
            .args(["--config", config])
            .assert()
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains(message));
    }
}

#[test]
fn environment_takes_precedence_over_the_file() {
    let dir = directory(&[("server.toml", "[server]\nlisten = \"127.0.0.1:0\"\n")]);
    server(dir.path())
        .args(["--config", "server.toml"])
        .env("MADRGUARD_SERVER_LISTEN", "0.0.0.0:0")
        .assert()
        .code(2)
        .stderr(predicate::str::contains(
            "refusing to listen on 0.0.0.0:0 without authentication",
        ));
}

#[test]
fn insecure_no_auth_contradicts_configured_authentication() {
    let dir = directory(&[(
        "server.toml",
        "[auth]\nissuer = \"https://idp.example\"\naudience = \"madrguard\"\n",
    )]);
    server(dir.path())
        .args(["--config", "server.toml", "--insecure-no-auth"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--insecure-no-auth contradicts"));
}

#[test]
fn help_and_version() {
    let dir = directory(&[]);
    server(dir.path())
        .arg("--help")
        .assert()
        .code(0)
        .stdout(
            predicate::str::contains("--config <FILE>")
                .and(predicate::str::contains("--insecure-no-auth")),
        )
        .stderr("");
    server(dir.path())
        .arg("--version")
        .assert()
        .code(0)
        .stdout(format!("madrguard-server {}\n", env!("CARGO_PKG_VERSION")))
        .stderr("");
}

#[test]
fn invalid_arguments_exit_with_two() {
    let dir = directory(&[]);
    for (args, message) in [
        (&["--confg", "server.toml"][..], "--confg"),
        (&["--config"][..], "a value is required"),
        (&["server.toml"][..], "unexpected argument"),
    ] {
        server(dir.path())
            .args(args)
            .assert()
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains(message));
    }
}

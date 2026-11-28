//! `enable` and the app's own callers: a unit whose recorded cases all pass can still crash the
//! app (Terser's `member(name, array)` was recorded with strings and called with AST nodes).
//! `enable` says how to replay the app's cases, and `--check-app` replays them and switches the
//! unit off again when they fail. Stand-in modules play the built Rust, so nothing is compiled.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rust_anything::app::{self, RecordOptions};
use rust_anything::bridge;
use rust_anything::walk::Canonical;

const CLI: &str = env!("CARGO_BIN_EXE_rust-anything");

/// Takes a string only, like a port written against the recorded JSON values.
const STRICT: &str = "def member(name, items):\n    if not isinstance(name, str):\n        raise TypeError('name must be a string')\n    return name in items\n\n\ndef shout(text):\n    return text.upper()\n";
/// Takes whatever the app passes.
const LENIENT: &str = "def member(name, items):\n    return name in items\n\n\ndef shout(text):\n    return text.upper()\n";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rust-anything-check-app-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/check-app");
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    dir.canonical().unwrap()
}

fn record_app(repo: &Path, python: &str) {
    app::record(&RecordOptions {
        repo,
        run: &[python.to_string(), "app.py".to_string()],
        inputs: Some(&repo.join("inputs.jsonl")),
        normalize: &[],
        name: Some("tags"),
        traps: false,
        timeout_secs: None,
        http: None,
        server_args: None,
        fresh: None,
        pace_ms: None,
        port: None,
        float_tolerance: None,
        float_files: &[],
        effects: None,
        ready_secs: None,
        ready_request: None,
        sandbox: false,
    })
    .unwrap();
}

/// Bridges `members.py` and puts `module` where the built crate's Python package would be.
fn bridged(repo: &Path, module: &str) -> PathBuf {
    let out = repo.join("rust/members-rs");
    bridge::bridge(&bridge::Options {
        root: repo,
        unit: "members.py",
        kind: None,
        out: Some(out.clone()),
        name: Some("members-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: None,
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap();
    let package = out.join("python/members_rs");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("__init__.py"), module).unwrap();
    out
}

fn enable(crate_dir: &Path, extra: &[&str]) -> Output {
    Command::new(CLI)
        .arg("enable")
        .arg(crate_dir)
        .arg("--force")
        .args(extra)
        .env_remove("RUST_ANYTHING_MODE")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn check_app_switches_a_unit_off_again_when_the_app_crashes() {
    let Some(python) = common::python() else {
        return;
    };
    let repo = scratch("rollback");
    record_app(&repo, python);
    let crate_dir = bridged(&repo, STRICT);
    let before = std::fs::read(repo.join("members.py")).unwrap();

    let out = enable(&crate_dir, &["--check-app"]);
    let said = text(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("switched off again"), "{said}");
    assert!(said.contains("0/2 app cases"), "{said}");
    assert_eq!(
        std::fs::read(repo.join("members.py")).unwrap(),
        before,
        "the unit is off: members.py is byte for byte as it was"
    );
    let log = std::fs::read_to_string(repo.join("rust/audit.jsonl")).unwrap();
    assert_eq!(
        log.lines().filter(|l| l.contains("\"on\"")).count(),
        1,
        "{log}"
    );
    assert_eq!(
        log.lines().filter(|l| l.contains("\"off\"")).count(),
        1,
        "{log}"
    );
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn check_app_keeps_a_unit_the_app_accepts() {
    let Some(python) = common::python() else {
        return;
    };
    let repo = scratch("keeps");
    record_app(&repo, python);
    let crate_dir = bridged(&repo, LENIENT);

    let out = enable(&crate_dir, &["--check-app"]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("app's own 2 cases match"), "{said}");
    assert!(
        std::fs::read_to_string(repo.join("members.py"))
            .unwrap()
            .contains(">>> rust-anything: members-rs is on"),
        "the unit stays on"
    );
    let json = enable(&crate_dir, &["--check-app", "--json"]);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(value["app"]["checked"]["passed"], 2, "{value}");
    assert_eq!(value["app"]["checked"]["rolled_back"], false, "{value}");
    let _ = std::fs::remove_dir_all(repo);
}

/// Without the flag a unit the app cannot use is still switched on, but the report line says how
/// to find out, with the command to run.
#[test]
fn enable_says_how_to_replay_the_app() {
    let Some(python) = common::python() else {
        return;
    };
    let repo = scratch("says");
    record_app(&repo, python);
    let crate_dir = bridged(&repo, STRICT);

    let out = enable(&crate_dir, &[]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("Not checked against the app"), "{said}");
    assert!(
        said.contains(&format!("rust-anything app replay {}", repo.display())),
        "{said}"
    );
    assert!(said.contains("--check-app"), "{said}");
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn enable_without_app_cases_says_to_record_them_and_check_app_refuses() {
    let Some(_python) = common::python() else {
        return;
    };
    let repo = scratch("no-cases");
    let crate_dir = bridged(&repo, LENIENT);
    let before = std::fs::read(repo.join("members.py")).unwrap();

    let out = enable(&crate_dir, &[]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("No app cases are recorded"), "{said}");
    assert!(said.contains("app record"), "{said}");
    assert!(said.contains("--check-app"), "{said}");

    let off = Command::new(CLI)
        .arg("disable")
        .arg(&crate_dir)
        .output()
        .unwrap();
    assert!(off.status.success(), "{}", text(&off));
    assert_eq!(std::fs::read(repo.join("members.py")).unwrap(), before);

    let out = enable(&crate_dir, &["--check-app"]);
    let said = text(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("--check-app"), "{said}");
    assert!(said.contains("No app cases"), "{said}");
    assert_eq!(
        std::fs::read(repo.join("members.py")).unwrap(),
        before,
        "nothing was switched on"
    );
    let _ = std::fs::remove_dir_all(repo);
}

//! Keeping the original clean: a unit left switched on makes the original partly Rust, and a
//! recording or comparison made against it would measure the port against itself (Terser's
//! `lib/utils/index.js`, enabled once and forgotten). `app record` and `record` refuse, `app
//! replay`, `diff` and `gate` warn, `doctor <repo>` names the files, and each says which command
//! switches the block off.

mod common;

use std::path::Path;
use std::process::{Command, Output};

use rust_anything::oracle;

const CLI: &str = env!("CARGO_BIN_EXE_rust-anything");
const LENIENT: &str = "def member(name, items):\n    return name in items\n\n\ndef shout(text):\n    return text.upper()\n";
const TITLE: &str = "def title(text):\n    return text.title()\n";

fn cli(args: &[&str], dir: &Path) -> Output {
    Command::new(CLI)
        .args(args)
        .arg(dir)
        .env_remove("RUST_ANYTHING_MODE")
        .env_remove(oracle::ALLOW)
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

/// The fixture app, recorded, with `members-rs` switched on and `strings-rs` bridged beside it.
fn switched_on(
    name: &str,
    python: &str,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let repo = common::check_app_repo(name);
    common::record_check_app(&repo, python);
    let members = common::bridge_python_unit(&repo, "members.py", "members-rs", LENIENT);
    let strings = common::bridge_python_unit(&repo, "strings.py", "strings-rs", TITLE);
    common::mark_built(&members);
    common::mark_built(&strings);
    let on = cli(&["enable", "--force"], &members);
    assert!(on.status.success(), "{}", text(&on));
    (repo, members, strings)
}

#[test]
fn find_names_the_block_and_the_crate_to_disable() {
    let Some(python) = common::python() else {
        return;
    };
    let (repo, members, _strings) = switched_on("find", python);
    let blocks = oracle::find(&repo);
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert_eq!(blocks[0].crate_name, "members-rs");
    assert_eq!(blocks[0].file, repo.join("members.py"));
    assert_eq!(blocks[0].crate_dir.as_deref(), Some(members.as_path()));
    let off = cli(&["disable"], &members);
    assert!(off.status.success(), "{}", text(&off));
    assert!(oracle::find(&repo).is_empty());
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn app_record_refuses_an_original_with_a_unit_switched_on() {
    let Some(python) = common::python() else {
        return;
    };
    let (repo, members, _strings) = switched_on("app-record", python);
    let out = Command::new(CLI)
        .args(["app", "record", "--no-traps", "--inputs"])
        .arg(repo.join("inputs.jsonl"))
        .arg(&repo)
        .args(["--", python, "app.py"])
        .env_remove(oracle::ALLOW)
        .output()
        .unwrap();
    let said = text(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("the original is partly Rust"), "{said}");
    assert!(said.contains("members.py (members-rs)"), "{said}");
    assert!(
        said.contains(&format!("rust-anything disable {}", members.display())),
        "{said}"
    );

    // Going ahead on purpose is possible, and said to be.
    let allowed = Command::new(CLI)
        .args(["app", "record", "--no-traps", "--inputs"])
        .arg(repo.join("inputs.jsonl"))
        .arg(&repo)
        .args(["--", python, "app.py"])
        .env(oracle::ALLOW, "1")
        .output()
        .unwrap();
    assert!(allowed.status.success(), "{}", text(&allowed));
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn app_replay_warns_and_still_runs() {
    let Some(python) = common::python() else {
        return;
    };
    let (repo, _members, _strings) = switched_on("app-replay", python);
    let out = cli(&["app", "replay"], &repo);
    let said = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        said.contains("warning: app replay: the original is partly Rust"),
        "{said}"
    );
    assert!(said.contains("rust-anything disable"), "{said}");
    let _ = std::fs::remove_dir_all(repo);
}

/// A unit's own block is neutralized by its kill switch while it records; another unit's is not.
#[test]
fn record_refuses_when_another_unit_is_on_but_not_for_its_own_block() {
    let Some(python) = common::python() else {
        return;
    };
    let (repo, members, strings) = switched_on("record", python);

    let other = cli(&["record", "--count", "3"], &strings);
    let said = text(&other);
    assert!(!other.status.success(), "{said}");
    assert!(said.contains("the original is partly Rust"), "{said}");
    assert!(said.contains("members.py (members-rs)"), "{said}");

    let own = cli(&["record", "--count", "3"], &members);
    assert!(own.status.success(), "{}", text(&own));

    // Switched off, the other unit records.
    let off = cli(&["disable"], &members);
    assert!(off.status.success(), "{}", text(&off));
    let clean = cli(&["record", "--count", "3"], &strings);
    assert!(clean.status.success(), "{}", text(&clean));
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn doctor_names_the_files_and_the_remedy() {
    let Some(python) = common::python() else {
        return;
    };
    let (repo, members, _strings) = switched_on("doctor", python);
    let out = Command::new(CLI)
        .args(["doctor", "--json"])
        .arg(&repo)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let check = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "original sources")
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(check["status"], "switched", "{check}");
    assert!(
        check["detail"]
            .as_str()
            .unwrap()
            .contains("members.py (members-rs)"),
        "{check}"
    );
    assert_eq!(
        check["fix"].as_str().unwrap(),
        format!("rust-anything disable {}", members.display())
    );
    assert!(
        !out.status.success(),
        "a switched-on original is required to be fixed"
    );

    let off = cli(&["disable"], &members);
    assert!(off.status.success(), "{}", text(&off));
    let out = Command::new(CLI)
        .args(["doctor", "--json"])
        .arg(&repo)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let check = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "original sources")
        .unwrap();
    assert_eq!(check["status"], "ok", "{check}");
    let _ = std::fs::remove_dir_all(repo);
}

//! `bridge`, `record` and `analyze` say when an export takes values the recorded cases can hold
//! only as JSON: a parameter typed `unknown`, `any` or `object`, or one typed by a class the unit
//! does not declare. Terser's `member(name, array)` was recorded with strings and called with AST
//! nodes; every recorded case matched and the app crashed at the first call.

mod common;

use std::path::{Path, PathBuf};

use rust_anything::analyze::analyze;
use rust_anything::bridge::{self, Kind, Options};
use rust_anything::harness::{self, RecordOptions};

const SOURCE: &str = r#"import type { AST_Node } from "./ast"

export function member(name: unknown, list: unknown[]): boolean {
  return list.includes(name)
}

export function visit(node: AST_Node, depth: number): number {
  return depth + 1
}

export function add(a: number, b: number): number {
  return a + b
}

export function words(text: string): string[] {
  return text.split(" ")
}
"#;

fn repo(name: &str) -> PathBuf {
    let repo = std::env::temp_dir().join(format!(
        "rust-anything-jsononly-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(
        repo.join("package.json"),
        r#"{ "name": "jsononly", "private": true, "type": "module" }"#,
    )
    .unwrap();
    std::fs::write(repo.join("src/loose.ts"), SOURCE).unwrap();
    repo
}

fn bridged(repo: &Path, file: &str, name: &str, kind: Option<Kind>) -> bridge::Outcome {
    bridge::bridge(&Options {
        root: repo,
        unit: file,
        kind,
        out: Some(repo.join("rust").join(name)),
        name: Some(name.into()),
        force: false,
        keep: Vec::new(),
        lang: None,
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap()
}

fn warning(notes: &[String]) -> Option<&String> {
    notes.iter().find(|n| n.starts_with("Warning:"))
}

#[test]
fn bridge_names_the_functions_that_take_values_a_recording_cannot_hold() {
    let repo = repo("bridge");
    let outcome = bridged(&repo, "src/loose.ts", "loose-rs", Some(Kind::Napi));
    let w = warning(&outcome.notes).unwrap_or_else(|| panic!("{:?}", outcome.notes));
    assert!(
        w.contains("`member` (`name`: unknown, `list`: unknown[])"),
        "{w}"
    );
    assert!(w.contains("`visit` (`node`: AST_Node)"), "{w}");
    assert!(!w.contains("`add`") && !w.contains("`words`"), "{w}");
    assert!(w.contains("recorded cases can hold only as JSON"), "{w}");
    assert!(w.contains("rust-anything enable --check-app"), "{w}");
    assert!(w.contains("rust-anything record --from-tests"), "{w}");
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn a_unit_of_plain_values_gets_no_warning() {
    let repo = repo("plain");
    std::fs::write(
        repo.join("src/plain.ts"),
        "export function add(a: number, b: number): number {\n  return a + b\n}\n",
    )
    .unwrap();
    let outcome = bridged(&repo, "src/plain.ts", "plain-rs", Some(Kind::Napi));
    assert!(warning(&outcome.notes).is_none(), "{:?}", outcome.notes);
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn analyze_puts_the_warning_on_the_unit() {
    let repo = repo("analyze");
    let report = analyze(&repo).unwrap();
    let unit = report
        .units
        .iter()
        .find(|u| u.files.iter().any(|f| f == "src/loose.ts"))
        .unwrap();
    let w = warning(&unit.notes).unwrap_or_else(|| panic!("{:?}", unit.notes));
    assert!(w.contains("`member`") && w.contains("`visit`"), "{w}");
    assert!(!w.contains("`add`"), "{w}");
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn record_repeats_the_warning_in_its_outcome() {
    if common::python().is_none() {
        return;
    }
    let repo = std::env::temp_dir().join(format!(
        "rust-anything-jsononly-record-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(
        repo.join("loose.py"),
        "def first(items, fallback=None):\n    return items[0] if items else fallback\n\n\ndef double(n: int) -> int:\n    return n * 2\n",
    )
    .unwrap();
    let dir = common::bridge_python_unit(&repo, "loose.py", "loose-rs", "");
    let outcome = harness::record(&RecordOptions {
        crate_dir: &dir,
        count: 5,
        inputs: None,
        module: None,
        resolve_from: None,
        node_args: &[],
        sandbox: false,
    })
    .unwrap();
    assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
    assert!(
        outcome.warnings[0].contains("`first` (`items`: unknown"),
        "{:?}",
        outcome.warnings
    );
    assert!(
        !outcome.warnings[0].contains("`double`"),
        "{:?}",
        outcome.warnings
    );
    assert!(outcome.warnings[0].contains("enable --check-app"));
    let _ = std::fs::remove_dir_all(repo);
}

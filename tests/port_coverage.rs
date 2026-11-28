//! `gate`'s port coverage: which lines of `src/port.rs` the recorded cases run. A port that
//! matches every recorded case can still hold branches no case reached, and `diff` says nothing
//! about them. The measurement builds a real PyO3 port instrumented, so these tests need
//! `python3`, cargo and `cargo-llvm-cov` (with `llvm-tools`), and skip without them.

mod common;

use std::path::{Path, PathBuf};

use rust_anything::bridge::{self, Manifest};
use rust_anything::gate::{self, GateOptions};
use rust_anything::harness::{self, RecordOptions};
use rust_anything::portcov::{self, FileLines, Measured, Outcome};

const CLI: &str = env!("CARGO_BIN_EXE_rust-anything");

/// `shout` has a branch for text of more than 100,000 bytes, which no recorded case reaches.
const PORT: &str = r#"//! The Rust port of `members.py`.

#![forbid(unsafe_code)]

/// Port of `member` (`members.py:5`).
pub fn member(name: String, items: Vec<String>) -> Result<bool, String> {
    Ok(items.contains(&name))
}

/// Port of `shout` (`members.py:9`).
pub fn shout(text: String) -> Result<String, String> {
    if text.len() > 100_000 {
        let mut out = String::new();
        for c in text.chars() {
            out.extend(c.to_uppercase());
        }
        return Ok(out);
    }
    Ok(text.to_uppercase())
}
"#;

fn have_the_tools() -> bool {
    common::python().is_some() && {
        let found = portcov::available();
        if !found {
            eprintln!(
                "skipped: cargo-llvm-cov was not found ({})",
                portcov::INSTALL
            );
        }
        found
    }
}

/// A real PyO3 crate for `members.py`, its port written and its cases recorded and built.
fn built_port(name: &str) -> (PathBuf, PathBuf) {
    let repo = common::check_app_repo(name);
    let dir = repo.join("rust/members-rs");
    bridge::bridge(&bridge::Options {
        root: &repo,
        unit: "members.py",
        kind: None,
        out: Some(dir.clone()),
        name: Some("members-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: None,
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap();
    std::fs::write(dir.join("src/port.rs"), PORT).unwrap();
    harness::record(&RecordOptions {
        crate_dir: &dir,
        count: 30,
        inputs: None,
        module: None,
        resolve_from: None,
        node_args: &[],
        sandbox: false,
    })
    .unwrap();
    harness::build(&dir).unwrap();
    (repo, dir)
}

fn line_of(source: &str, needle: &str) -> usize {
    source.lines().position(|l| l.contains(needle)).unwrap() + 1
}

/// The built extension module the Python package loads.
fn native(dir: &Path) -> Vec<u8> {
    let found: Vec<PathBuf> = walk(dir)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n == "_native.abi3.so" || n == "_native.pyd")
        })
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    std::fs::read(&found[0]).unwrap()
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn the_lines_no_case_ran_are_named() {
    if !have_the_tools() {
        return;
    }
    let (repo, dir) = built_port("coverage");
    let manifest = Manifest::load(&dir).unwrap();
    let normal = native(&dir);
    let Outcome::Measured(measured) = portcov::measure(&dir, &manifest, Path::new(CLI)) else {
        panic!("not measured");
    };
    let port = &measured.files[0];
    assert_eq!(port.file, "src/port.rs");
    let first = line_of(PORT, "let mut out = String::new();");
    let last = line_of(PORT, "return Ok(out);");
    assert_eq!(
        port.missed,
        [(first, last)],
        "the branch for long text is the one range no case ran: {port:?}"
    );
    assert!(measured.percent() > 50.0 && measured.percent() < 100.0);
    assert!(
        measured
            .summary(30)
            .contains(&format!("src/port.rs:{first}-{last}")),
        "{}",
        measured.summary(30)
    );
    // The bindings in lib.rs are generated; only the crate's own sources are counted.
    assert!(measured.files.iter().all(|f| f.file != "src/lib.rs"));

    // The normal build is back in place, not the instrumented one.
    assert!(
        native(&dir) == normal,
        "the library is the normal build again"
    );
    let after = harness::diff(&harness::DiffOptions {
        crate_dir: &dir,
        module: None,
        ignore_key_order: false,
        float_tolerance: None,
        node_args: &[],
    })
    .unwrap();
    assert_eq!(after.failed, 0, "{:?}", after.mismatches);
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn min_port_coverage_makes_the_check_fail_and_the_default_only_reports() {
    if !have_the_tools() {
        return;
    }
    let (repo, dir) = built_port("min-coverage");
    let check = |opts: &GateOptions| {
        let outcome = gate::gate_with(&dir, &[], opts).unwrap();
        outcome
            .checks
            .into_iter()
            .find(|c| c.name == "port coverage")
            .expect("a port coverage check")
    };
    let report = check(&GateOptions {
        port_coverage: true,
        min_port_coverage: None,
        exe: Some(CLI.into()),
    });
    assert!(report.passed, "informational: {}", report.detail);
    assert!(
        report.detail.contains("not run: src/port.rs:"),
        "{}",
        report.detail
    );

    let strict = check(&GateOptions {
        port_coverage: true,
        min_port_coverage: Some(99.5),
        exe: Some(CLI.into()),
    });
    assert!(!strict.passed, "{}", strict.detail);
    assert!(
        strict.detail.contains("below the required 99.5%"),
        "{}",
        strict.detail
    );
    assert!(
        strict
            .fix
            .as_deref()
            .unwrap_or_default()
            .contains("record --inputs")
    );

    let lax = check(&GateOptions {
        port_coverage: false,
        min_port_coverage: Some(10.0),
        exe: Some(CLI.into()),
    });
    assert!(lax.passed, "{}", lax.detail);

    // Without the option the library's gate has no such check.
    let plain = gate::gate(&dir, &[]).unwrap();
    assert!(plain.checks.iter().all(|c| c.name != "port coverage"));
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn ranges_and_the_summary_are_exact() {
    assert_eq!(portcov::ranges(&[]), []);
    assert_eq!(
        portcov::ranges(&[9, 3, 4, 5, 5, 11, 12]),
        [(3, 5), (9, 9), (11, 12)]
    );

    let measured = Measured {
        files: vec![
            FileLines {
                file: "src/port.rs".into(),
                covered: 8,
                total: 13,
                missed: vec![(13, 17), (40, 40)],
            },
            FileLines {
                file: "src/util.rs".into(),
                covered: 2,
                total: 4,
                missed: vec![(3, 4)],
            },
        ],
    };
    assert_eq!((measured.covered(), measured.total()), (10, 17));
    assert_eq!(
        measured.summary(30),
        "58.8% of 17 lines run by the recorded cases (10/17) [src/port.rs 8/13, src/util.rs 2/4]; not run: src/port.rs:13-17, 40; src/util.rs:3-4"
    );
    // Only so many ranges are named, and the rest counted.
    assert_eq!(
        measured.missed_lines(2),
        "src/port.rs:13-17, 40; and 1 more range"
    );
    let all = Measured {
        files: vec![FileLines {
            file: "src/port.rs".into(),
            covered: 3,
            total: 3,
            missed: vec![],
        }],
    };
    assert_eq!(
        all.summary(30),
        "100.0% of 3 lines run by the recorded cases (3/3); every line ran"
    );
}

#[test]
fn an_lcov_report_gives_the_crates_own_sources_only() {
    let dir = std::env::temp_dir().join(format!("rust-anything-lcov-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for f in ["port.rs", "lib.rs", "extra.rs"] {
        std::fs::write(dir.join("src").join(f), "").unwrap();
    }
    let at = |f: &str| dir.join("src").join(f).canonicalize().unwrap();
    let lcov = format!(
        "SF:{}\nFN:1,a\nDA:1,3\nDA:2,0\nDA:3,0\nDA:5,1,abc\nend_of_record\nSF:{}\nDA:1,0\nend_of_record\nSF:{}\nDA:7,0\nend_of_record\nSF:/registry/serde/src/lib.rs\nDA:1,0\nend_of_record\n",
        at("port.rs").display(),
        at("lib.rs").display(),
        at("extra.rs").display(),
    );
    let files = portcov::parse_lcov(&lcov, &dir);
    assert_eq!(
        files,
        [
            FileLines {
                file: "src/port.rs".into(),
                covered: 2,
                total: 4,
                missed: vec![(2, 3)],
            },
            FileLines {
                file: "src/extra.rs".into(),
                covered: 0,
                total: 1,
                missed: vec![(7, 7)],
            },
        ],
        "the port first, the generated bindings and other packages left out"
    );
    let _ = std::fs::remove_dir_all(dir);
}

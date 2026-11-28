//! How much of the port the recorded cases run.
//!
//! A port that passes every recorded case may still have branches no case reached: a `diff` that
//! agrees proves nothing about a line nobody executed (Terser's `indexOf` early return was one).
//! `gate` builds the port with coverage instrumentation in its own target folder, replays the
//! recorded cases through it (`build` and `diff` in a child process, so the profile data lands
//! where `cargo llvm-cov report` reads it) and lists the lines of `src/*.rs` (the bindings in
//! `lib.rs` are generated and left out) that no case ran. The answer is a list of lines to write
//! inputs for, not a number to raise: a recorded case that runs a line and checks nothing about
//! it still passes.
//!
//! Needs `cargo-llvm-cov` and the `llvm-tools` component. TS/JS (napi) and Python (PyO3) crates
//! only; the other bridges build their port another way.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};

use crate::bridge::{Kind, Manifest};

/// How to get the tool.
pub const INSTALL: &str =
    "cargo install cargo-llvm-cov --locked && rustup component add llvm-tools-preview";

/// One source file's line coverage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileLines {
    /// Relative to the crate folder, `/` separated: `src/port.rs`.
    pub file: String,
    pub covered: usize,
    pub total: usize,
    /// Inclusive line ranges no recorded case ran.
    pub missed: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    pub files: Vec<FileLines>,
}

impl Measured {
    pub fn covered(&self) -> usize {
        self.files.iter().map(|f| f.covered).sum()
    }

    pub fn total(&self) -> usize {
        self.files.iter().map(|f| f.total).sum()
    }

    /// Percent of lines run, 100 when the files have none.
    pub fn percent(&self) -> f64 {
        match self.total() {
            0 => 100.0,
            total => self.covered() as f64 * 100.0 / total as f64,
        }
    }

    /// `87.3% of 150 lines run by the recorded cases (131/150); not run: src/port.rs:40-44, 88`,
    /// naming at most `shown` ranges.
    pub fn summary(&self, shown: usize) -> String {
        let mut out = format!(
            "{:.1}% of {} line{} run by the recorded cases ({}/{})",
            self.percent(),
            self.total(),
            if self.total() == 1 { "" } else { "s" },
            self.covered(),
            self.total()
        );
        let files: Vec<String> = self
            .files
            .iter()
            .map(|f| format!("{} {}/{}", f.file, f.covered, f.total))
            .collect();
        if files.len() > 1 {
            out.push_str(&format!(" [{}]", files.join(", ")));
        }
        let missed = self.missed_lines(shown);
        if missed.is_empty() {
            out.push_str("; every line ran");
        } else {
            out.push_str(&format!("; not run: {missed}"));
        }
        out
    }

    /// `src/port.rs:40-44, 88; src/util.rs:3`, naming at most `shown` ranges and counting the
    /// rest.
    pub fn missed_lines(&self, shown: usize) -> String {
        let mut left = shown;
        let mut hidden = 0;
        let mut parts = Vec::new();
        for f in self.files.iter().filter(|f| !f.missed.is_empty()) {
            let take = left.min(f.missed.len());
            left -= take;
            hidden += f.missed.len() - take;
            if take == 0 {
                continue;
            }
            let ranges: Vec<String> = f.missed[..take]
                .iter()
                .map(|&(a, b)| {
                    if a == b {
                        a.to_string()
                    } else {
                        format!("{a}-{b}")
                    }
                })
                .collect();
            parts.push(format!("{}:{}", f.file, ranges.join(", ")));
        }
        let mut out = parts.join("; ");
        if hidden > 0 {
            out.push_str(&format!(
                "; and {hidden} more range{}",
                if hidden == 1 { "" } else { "s" }
            ));
        }
        out
    }
}

/// What a measurement came to.
#[derive(Debug)]
pub enum Outcome {
    Measured(Measured),
    /// Not measured, and why: the tool is missing, or the bridge is not one this covers.
    Skipped(String),
    /// Started, and failed.
    Failed(String),
}

/// Whether `cargo llvm-cov` runs.
pub fn available() -> bool {
    Command::new("cargo")
        .args(["llvm-cov", "--version"])
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Inclusive ranges of consecutive line numbers: `[3, 4, 5, 9]` is `[(3, 5), (9, 9)]`.
pub fn ranges(lines: &[usize]) -> Vec<(usize, usize)> {
    let mut sorted = lines.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for line in sorted {
        match out.last_mut() {
            Some((_, end)) if *end + 1 == line => *end = line,
            _ => out.push((line, line)),
        }
    }
    out
}

/// The files of an lcov report that are the crate's own sources (not `lib.rs`, the generated
/// bindings), with the lines no case ran.
pub fn parse_lcov(text: &str, crate_dir: &Path) -> Vec<FileLines> {
    let crate_dir = crate_dir
        .canonicalize()
        .unwrap_or_else(|_| crate_dir.into());
    let mut files = Vec::new();
    let mut current: Option<(String, Vec<(usize, u64)>)> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            current = Some((path.to_string(), Vec::new()));
        } else if let Some(rest) = line.strip_prefix("DA:") {
            if let (Some((_, lines)), Some((n, count))) = (current.as_mut(), rest.split_once(','))
                && let (Ok(n), Ok(count)) = (
                    n.parse::<usize>(),
                    count.split(',').next().unwrap_or("0").parse::<u64>(),
                )
            {
                lines.push((n, count));
            }
        } else if line == "end_of_record"
            && let Some((path, lines)) = current.take()
        {
            let path = PathBuf::from(&path);
            let path = path.canonicalize().unwrap_or(path);
            let Ok(rel) = path.strip_prefix(&crate_dir) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if !rel.starts_with("src/") || rel == "src/lib.rs" {
                continue;
            }
            let missed: Vec<usize> = lines
                .iter()
                .filter(|(_, c)| *c == 0)
                .map(|(n, _)| *n)
                .collect();
            files.push(FileLines {
                file: rel,
                covered: lines.len() - missed.len(),
                total: lines.len(),
                missed: ranges(&missed),
            });
        }
    }
    files.sort_by(|a, b| {
        // The port first.
        (a.file != "src/port.rs", &a.file).cmp(&(b.file != "src/port.rs", &b.file))
    });
    files
}

fn child(exe: &Path, subcommand: &str, crate_dir: &Path, target: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg(subcommand)
        .arg(crate_dir)
        .env("CARGO_TARGET_DIR", target)
        .env("RUSTFLAGS", "-C instrument-coverage")
        .env("LLVM_PROFILE_FILE", target.join("portcov-%p-%m.profraw"))
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove(crate::oracle::ALLOW);
    cmd
}

/// Builds the port instrumented, replays the recorded cases through it and reads the line
/// coverage. The crate's built library is put back as it was (a normal build) before returning.
pub fn measure(crate_dir: &Path, manifest: &Manifest, exe: &Path) -> Outcome {
    if !matches!(manifest.kind, Kind::Napi | Kind::Pyo3) {
        return Outcome::Skipped(format!(
            "not measured for this bridge ({:?}): only napi and PyO3 crates are built the way it needs",
            manifest.kind
        ));
    }
    if !available() {
        return Outcome::Skipped(format!("cargo-llvm-cov is not installed: {INSTALL}"));
    }
    let outcome = run(crate_dir, exe);
    // The instrumented library was installed where the loader reads it.
    let restored = crate::harness::build(crate_dir);
    match (outcome, restored) {
        (Ok(measured), Ok(_)) => Outcome::Measured(measured),
        (Ok(_), Err(e)) => Outcome::Failed(format!(
            "measured, but the normal build did not come back: {e:#}"
        )),
        (Err(e), _) => Outcome::Failed(format!("{e:#}")),
    }
}

fn run(crate_dir: &Path, exe: &Path) -> Result<Measured> {
    // `cargo llvm-cov report` looks for its data in `<CARGO_TARGET_DIR>/llvm-cov-target`.
    let base = crate_dir.join("target").join("portcov");
    let target = base.join("llvm-cov-target");
    std::fs::create_dir_all(&target)?;
    for entry in std::fs::read_dir(&target)?.flatten() {
        if entry.path().extension().is_some_and(|e| e == "profraw") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let built = crate::process::output(
        &mut child(exe, "build", crate_dir, &target),
        crate::process::BUILD,
    )?;
    if !built.success() {
        bail!(
            "the instrumented build failed:\n{}",
            last_lines(&built.stderr_text(), 12)
        );
    }
    // A failing diff still ran the cases: the coverage is what is asked for here.
    crate::process::output(
        &mut child(exe, "diff", crate_dir, &target),
        crate::process::TESTS,
    )?;
    let has_data = std::fs::read_dir(&target)?
        .flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "profraw"));
    if !has_data {
        bail!(
            "the recorded cases wrote no profile data (the loaded library did not exit normally, or the host runtime ran no case)"
        );
    }
    let mut report = Command::new("cargo");
    report
        .args([
            "llvm-cov",
            "report",
            "--release",
            "--lcov",
            "--manifest-path",
        ])
        .arg(crate_dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", &base)
        .env_remove("RUSTFLAGS")
        .env_remove("LLVM_PROFILE_FILE");
    let out = crate::process::output(&mut report, crate::process::BUILD)?;
    if !out.success() {
        bail!(
            "cargo llvm-cov report failed:\n{}",
            last_lines(&out.stderr_text(), 8)
        );
    }
    let files = parse_lcov(&out.stdout_text(), crate_dir);
    if files.is_empty() {
        bail!("the coverage report holds no file under src/");
    }
    Ok(Measured { files })
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

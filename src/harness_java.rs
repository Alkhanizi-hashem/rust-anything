//! The Java side of record, build, diff and bench. A generated driver calls the unit's static
//! methods by reflection: compiled with the original sources to record, and with the JNI
//! wrapper classes over the Rust library to diff.

use crate::walk::Canonical;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::bridge::Manifest;
use crate::harness::{BenchRow, CASES, DiffOutcome};

const WORK_DIR: &str = ".rust-anything";

fn run(cmd: &mut Command, what: &str) -> Result<()> {
    let _scratch = crate::harness::scratch_cwd(cmd)?;
    let output = cmd.output().with_context(|| format!("running {what}"))?;
    if !output.status.success() {
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let tail: Vec<&str> = text
            .lines()
            .filter(|l| !l.starts_with("Picked up JAVA_TOOL_OPTIONS"))
            .rev()
            .take(30)
            .collect();
        bail!(
            "{what} failed ({}):\n{}",
            output.status,
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        );
    }
    Ok(())
}

fn java_files(dir: &Path) -> Vec<PathBuf> {
    crate::walk::builder(dir)
        .require_git(false)
        .build()
        .flatten()
        .map(|e| e.into_path())
        .filter(|p| p.extension().is_some_and(|e| e == "java"))
        .collect()
}

/// Compiles the driver with the original sources (`rust: false`) or the wrapper classes.
fn compile(crate_dir: &Path, m: &Manifest, rust: bool) -> Result<PathBuf> {
    let work = crate_dir.canonical()?.join(WORK_DIR);
    let support = work.join("java-support/rust-anything");
    std::fs::create_dir_all(&support)?;
    std::fs::write(
        support.join("RustAnythingJson.java"),
        crate::codegen_java::JSON_JAVA,
    )?;
    std::fs::write(
        support.join("RustAnythingDriver.java"),
        crate::codegen_java::DRIVER_JAVA,
    )?;
    let classes = work.join(if rust { "java-rust" } else { "java-original" });
    if classes.exists() {
        std::fs::remove_dir_all(&classes)?;
    }
    std::fs::create_dir_all(&classes)?;
    let mut sources = java_files(&work.join("java-support"));
    let mut lazy: Option<(Vec<PathBuf>, std::ffi::OsString)> = None;
    if rust {
        sources.extend(
            java_files(&crate_dir.join("java"))
                .into_iter()
                .filter(|p| !p.ends_with("rustanything/RustAnythingJson.java")),
        );
    } else {
        // The whole source tree: the unit's classes may use others from the same module.
        let ws = crate::lang::java::discover(&m.root)?;
        sources.extend(
            ws.files
                .iter()
                .filter(|f| f.kind == crate::ts::discover::FileKind::Source)
                .map(|f| m.root.join(&f.path)),
        );
        lazy = lazy_sources(m, &sources_support(&work));
    }
    let compile_with = |sources: &[PathBuf], sourcepath: Option<&std::ffi::OsStr>| {
        let mut javac = Command::new("javac");
        javac.args(["-encoding", "UTF-8", "-nowarn"]);
        let user = user_classpath();
        if !user.is_empty() {
            javac.arg("-cp").arg(std::env::join_paths(user)?);
        }
        if let Some(path) = sourcepath {
            javac.arg("-sourcepath").arg(path);
        }
        run(
            javac.arg("-d").arg(&classes).args(sources),
            if rust {
                "javac (driver and wrapper classes)"
            } else {
                "javac (driver and original sources)"
            },
        )
    };
    // The wrapper of a class that keeps functions is the original file, with its imports of the
    // repository's other classes: they are found on the source path, as the original's are.
    let rust_roots = if rust {
        lazy_sources(m, &[]).map(|(_, path)| path)
    } else {
        None
    };
    let result = if let Some(path) = &rust_roots {
        compile_with(&sources, Some(path)).or_else(|_| compile_with(&sources, None))
    } else {
        match lazy {
            // The unit's files, and only the classes they use: a repository's other modules may not
            // build here (Bazel's need a newer JDK than most machines have).
            Some((files, path)) => compile_with(&files, Some(&path)).or_else(|first| {
                let reset = || {
                    let _ = std::fs::remove_dir_all(&classes)
                        .and_then(|()| std::fs::create_dir_all(&classes));
                };
                reset();
                // Annotation processors (AutoValue) run only on the files javac is given, not on
                // the ones it finds on the source path: give it the whole folder of each
                // bridged file, and the rest still from the source path.
                let mut folder = files.clone();
                for dir in files.iter().filter_map(|f| f.parent()) {
                    for sibling in java_files(dir) {
                        if sibling.parent() == Some(dir) && !folder.contains(&sibling) {
                            folder.push(sibling);
                        }
                    }
                }
                if folder.len() > files.len() && compile_with(&folder, Some(&path)).is_ok() {
                    return Ok(());
                }
                reset();
                compile_with(&sources, None).map_err(|_| first)
            }),
            None => compile_with(&sources, None),
        }
    };
    result.map_err(|e| {
        let text = format!("{e:#}");
        if missing_classes(&text) {
            anyhow::anyhow!(
                "{text}\n\nThe sources use classes from outside their tree (a library or another \
                 module). Set CLASSPATH to the jars and class folders the project builds against \
                 and run again: javac and the driver both read it."
            )
        } else {
            e
        }
    })?;
    Ok(classes)
}

/// The support files, as `lazy_sources` starts from them.
fn sources_support(work: &Path) -> Vec<PathBuf> {
    java_files(&work.join("java-support"))
}

/// The files javac starts from when it may find the rest on a source path: the driver, and the
/// files the bridged functions come from, with the source roots of those files (a file's folder
/// minus its `package`). `None` when a root cannot be worked out.
fn lazy_sources(m: &Manifest, support: &[PathBuf]) -> Option<(Vec<PathBuf>, std::ffi::OsString)> {
    let mut files: Vec<String> = m.exports.iter().map(|e| e.file.clone()).collect();
    files.extend(m.classes.iter().map(|c| c.file.clone()));
    files.sort();
    files.dedup();
    if files.is_empty() {
        return None;
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut sources = support.to_vec();
    for file in files {
        let path = m.root.join(&file);
        let text = std::fs::read_to_string(&path).ok()?;
        let package = text.lines().find_map(|l| {
            l.trim()
                .strip_prefix("package ")
                .map(|p| p.trim_end_matches(';').trim().to_string())
        })?;
        let mut root = path.parent()?.to_path_buf();
        for _ in package.split('.').filter(|p| !p.is_empty()) {
            root = root.parent()?.to_path_buf();
        }
        if !roots.contains(&root) {
            roots.push(root);
        }
        sources.push(path);
    }
    Some((sources, std::env::join_paths(roots).ok()?))
}

/// Whether javac failed on types it could not find, as a Gradle or Maven module compiled
/// without its dependencies does.
fn missing_classes(javac: &str) -> bool {
    javac.lines().any(|l| {
        l.contains(": error: cannot find symbol")
            || (l.contains(": error: package ") && l.ends_with(" does not exist"))
    })
}

/// The CLASSPATH variable's entries, which `-cp` would otherwise replace. Made absolute, since
/// javac and java run in a scratch folder; a `lib/*` entry keeps its `*`.
fn user_classpath() -> Vec<PathBuf> {
    std::env::var_os("CLASSPATH")
        .map(|v| {
            std::env::split_paths(&v)
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| std::path::absolute(&p).unwrap_or(p))
                .collect()
        })
        .unwrap_or_default()
}

fn driver(
    crate_dir: &Path,
    m: &Manifest,
    mode: &str,
    cases: &Path,
    out: &Path,
    min_ms: u64,
    rust: bool,
) -> Result<()> {
    let mut cmd = driver_command(crate_dir, m, mode, cases, out, min_ms, rust)?;
    run(&mut cmd, &format!("java driver ({mode})"))
}

/// Java class files for a dexed on-device run: support driver plus either the original Java
/// sources (`rust: false`) or the generated JNI wrappers (`rust: true`).
pub(crate) fn android_classes(crate_dir: &Path, m: &Manifest, rust: bool) -> Result<Vec<PathBuf>> {
    let classes = compile(crate_dir, m, rust)?;
    Ok(crate::walk::builder(&classes)
        .require_git(false)
        .build()
        .flatten()
        .map(|e| e.into_path())
        .filter(|p| p.extension().is_some_and(|e| e == "class"))
        .collect())
}

fn driver_command(
    crate_dir: &Path,
    m: &Manifest,
    mode: &str,
    cases: &Path,
    out: &Path,
    min_ms: u64,
    rust: bool,
) -> Result<Command> {
    let classes = compile(crate_dir, m, rust)?;
    let mut classpath = vec![classes];
    if rust {
        classpath.push(compile(crate_dir, m, false)?);
    }
    classpath.extend(user_classpath());
    let classpath = std::env::join_paths(classpath)?;
    let work = crate_dir.join(WORK_DIR);
    let targets = work.join("targets.json");
    std::fs::write(&targets, crate::codegen_java::targets(m).to_string())?;
    let mut cmd = Command::new("java");
    cmd.arg("-Dfile.encoding=UTF-8");
    if rust {
        let lib = crate::harness_c::built_library(crate_dir, m)?;
        cmd.arg(format!(
            "-Drust-anything.lib.{}={}",
            m.lib_name(),
            lib.canonical()?.display()
        ));
    }
    cmd.arg("-cp")
        .arg(&classpath)
        .arg("rustanything.RustAnythingDriver")
        .arg(mode)
        .arg(&targets)
        .arg(cases)
        .arg(out)
        .arg(min_ms.to_string());
    Ok(cmd)
}

pub fn record(
    crate_dir: &Path,
    m: &Manifest,
    cases: &[Value],
    sandbox: Option<&Path>,
) -> Result<PathBuf> {
    std::fs::create_dir_all(crate_dir.join(WORK_DIR))?;
    let out = crate_dir.join(CASES);
    crate::harness::record_cases(
        cases,
        &crate_dir.join(WORK_DIR),
        &out,
        "java driver (record)",
        sandbox,
        |inputs, part| driver_command(crate_dir, m, "record", inputs, part, 0, false),
    )?;
    Ok(out)
}

pub fn diff(crate_dir: &Path, m: &Manifest) -> Result<DiffOutcome> {
    let cases = crate_dir.join(CASES);
    if !cases.exists() {
        bail!(
            "no {CASES} in {} (run `rust-anything record` first)",
            crate_dir.display()
        );
    }
    let out = crate_dir.join(WORK_DIR).join("diff.json");
    driver(crate_dir, m, "diff", &cases, &out, 0, true)?;
    Ok(serde_json::from_str(&std::fs::read_to_string(&out)?)?)
}

pub fn bench(crate_dir: &Path, m: &Manifest, min_ms: u64) -> Result<Vec<BenchRow>> {
    let cases = crate_dir.join(CASES);
    if !cases.exists() {
        bail!(
            "no {CASES} in {} (run `rust-anything record` first)",
            crate_dir.display()
        );
    }
    let mut timings = Vec::new();
    for rust in [false, true] {
        let out = crate_dir.join(WORK_DIR).join(if rust {
            "bench-rust.json"
        } else {
            "bench-original.json"
        });
        driver(crate_dir, m, "bench", &cases, &out, min_ms, rust)?;
        timings.push(serde_json::from_str(&std::fs::read_to_string(&out)?)?);
    }
    Ok(crate::harness::bench_rows(m, &timings[0], &timings[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_classes_spots_the_two_javac_errors_a_classpath_fixes() {
        assert!(missing_classes(
            "src/Text.java:3: error: cannot find symbol\n  symbol: class StringUtils\n1 error"
        ));
        assert!(missing_classes(
            "src/Text.java:1: error: package org.apache.commons.lang3 does not exist\nimport org.apache.commons.lang3.StringUtils;"
        ));
        assert!(!missing_classes(
            "src/Text.java:5: error: incompatible types: int cannot be converted to String\n1 error"
        ));
        assert!(!missing_classes(""));
    }

    #[test]
    fn java_files_finds_nested_java_files_without_git() {
        let dir = std::env::temp_dir().join(format!("ra-java-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("com").join("example")).unwrap();
        std::fs::write(dir.join("Text.java"), "class Text {}").unwrap();
        std::fs::write(dir.join("com/example/Util.java"), "class Util {}").unwrap();
        std::fs::write(dir.join("com/example/Other.kt"), "object Other").unwrap();
        let mut found: Vec<PathBuf> = java_files(&dir)
            .into_iter()
            .map(|p| p.strip_prefix(&dir).unwrap().to_path_buf())
            .collect();
        found.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            [
                Path::new("Text.java").to_path_buf(),
                Path::new("com").join("example").join("Util.java"),
            ]
        );
    }
}

//! `--normalize stack-frames`: a host prints the stack of an error (Node's `at fn (file:1:2)`,
//! Java's `\tat ...`, Python's `File "x.py", line 3`), and a port prints the same message without
//! the host's internals. With the normalizer the frames are removed from both sides, saved with
//! the cases, and the message is what is compared.

mod common;

use std::path::{Path, PathBuf};

use rust_anything::app::{self, RecordOptions, ReplayOptions};

/// Fails with a traceback whose frames hold the repository's path.
const ORIGINAL: &str = r#"import sys


def check(word):
    if word == "bad":
        raise ValueError("bad input: " + word)
    return word


print(check(sys.argv[1]))
"#;

/// The same message and exit code, and none of the host's frames.
const PORT: &str = r#"#!/bin/sh
if [ "$1" = bad ]; then
  echo "Traceback (most recent call last):" >&2
  echo "ValueError: bad input: $1" >&2
  exit 1
fi
echo "$1"
"#;

/// Differs in the message itself.
const WRONG_MESSAGE: &str = r#"#!/bin/sh
if [ "$1" = bad ]; then
  echo "Traceback (most recent call last):" >&2
  echo "ValueError: bad input" >&2
  exit 1
fi
echo "$1"
"#;

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rust-anything-frames-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tool.py"), ORIGINAL).unwrap();
    std::fs::write(dir.join("port.sh"), PORT).unwrap();
    std::fs::write(dir.join("wrong.sh"), WRONG_MESSAGE).unwrap();
    std::fs::write(
        dir.join("inputs.jsonl"),
        "{\"name\": \"fine\", \"args\": [\"ok\"]}\n{\"name\": \"fails\", \"args\": [\"bad\"]}\n",
    )
    .unwrap();
    dir
}

fn record(repo: &Path, python: &str, normalize: &[String]) {
    app::record(&RecordOptions {
        repo,
        run: &[python.to_string(), "tool.py".to_string()],
        inputs: Some(&repo.join("inputs.jsonl")),
        normalize,
        name: Some("tool"),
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

fn replay(repo: &Path, script: &str) -> app::ReplayOutcome {
    app::replay(&ReplayOptions {
        repo,
        build: Some(&format!("sh {}", repo.join(script).display())),
        timeout_secs: None,
        port: None,
        case: None,
    })
    .unwrap()
}

#[test]
fn a_port_without_the_hosts_frames_passes_with_the_normalizer() {
    let Some(python) = common::python() else {
        return;
    };
    let repo = repo("with");
    record(&repo, python, &["stack-frames".to_string()]);

    let config: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(app::cases_dir(&repo).join(app::CONFIG_FILE)).unwrap(),
    )
    .unwrap();
    assert_eq!(config["normalize"], serde_json::json!(["stack-frames"]));
    let stderr = std::fs::read_to_string(app::cases_dir(&repo).join("fails.stderr")).unwrap();
    assert!(
        !stderr.contains("File \""),
        "frames are not saved:\n{stderr}"
    );
    assert!(stderr.contains("ValueError: bad input: bad"), "{stderr}");

    let ok = replay(&repo, "port.sh");
    assert_eq!((ok.passed, ok.total), (2, 2), "{:?}", ok.failures);
    // The original replays too: its own frames come out of its side as well.
    let original = app::replay(&ReplayOptions {
        repo: &repo,
        build: None,
        timeout_secs: None,
        port: None,
        case: None,
    })
    .unwrap();
    assert_eq!(original.passed, original.total, "{:?}", original.failures);

    // The message is still compared.
    let wrong = replay(&repo, "wrong.sh");
    assert_eq!(wrong.failures.len(), 1, "{:?}", wrong.failures);
    assert_eq!(wrong.failures[0].case, "fails");
    let _ = std::fs::remove_dir_all(repo);
}

/// Without the normalizer the same port fails on the frames: this is what it is for.
#[test]
fn without_the_normalizer_the_frames_fail_the_port() {
    let Some(python) = common::python() else {
        return;
    };
    let repo = repo("without");
    record(&repo, python, &[]);
    let out = replay(&repo, "port.sh");
    assert_eq!(out.failures.len(), 1, "{:?}", out.failures);
    assert_eq!(out.failures[0].case, "fails");
    let _ = std::fs::remove_dir_all(repo);
}

//! Source maps against what Terser 5.51.4 wrote. `fixtures/sourcemap_cli.jsonl` holds command lines
//! with the files they read and the code and `.map` file Terser's own CLI produced (written by
//! `scripts/check-sourcemap-fixtures.mjs`); `fixtures/resolve_uri.json` holds what the input map
//! reader makes of a `sourceRoot` and a source (`scripts/check-sourcemap-resolve.mjs`).
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use terser_core::jsvalue::json_parse;
use terser_core::sourcemap::Consumer;

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).expect("fixture")
}

#[test]
fn the_cli_writes_the_code_and_map_terser_wrote() {
    let cases: Vec<Value> = fixture("sourcemap_cli.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).expect("line"))
        .collect();
    assert!(cases.len() >= 40);
    let dir: PathBuf =
        std::env::temp_dir().join(format!("terser-rs-sourcemap-{}", std::process::id()));
    let mut failures = Vec::new();
    for (n, case) in cases.iter().enumerate() {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let mut inputs = Vec::new();
        for (name, text) in case["files"].as_object().expect("files") {
            std::fs::write(dir.join(name), text.as_str().expect("text")).expect("write");
            if name.ends_with(".js") {
                inputs.push(name.clone());
            }
        }
        let args: Vec<String> = case["args"]
            .as_array()
            .expect("args")
            .iter()
            .map(|a| a.as_str().expect("arg").to_string())
            .collect();
        let out = Command::new(env!("CARGO_BIN_EXE_terser"))
            .current_dir(&dir)
            .args(&inputs)
            .args(&args)
            .args(["-o", "out.js"])
            .output()
            .expect("run terser");
        let code = std::fs::read_to_string(dir.join("out.js")).unwrap_or_default();
        let map = std::fs::read_to_string(dir.join("out.js.map")).ok();
        if !out.status.success()
            || Some(code.as_str()) != case["code"].as_str()
            || map.as_deref() != case["map"].as_str()
        {
            failures.push(format!("case {n}: {inputs:?} {args:?}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn source_roots_resolve_as_resolve_uri_does() {
    let cases: Vec<Value> = serde_json::from_str(&fixture("resolve_uri.json")).expect("json");
    assert!(cases.len() > 1000);
    let mut failures = Vec::new();
    for c in &cases {
        let (root, source, expected) = (
            c[0].as_str().unwrap(),
            c[1].as_str().unwrap(),
            c[2].as_str().unwrap(),
        );
        let map = json_parse(
            &serde_json::json!({
                "version": 3, "sourceRoot": root, "sources": [source], "names": [], "mappings": ""
            })
            .to_string(),
        )
        .expect("map");
        let got = Consumer::new(&map).expect("consumer").sources[0].clone();
        if got != expected {
            failures.push(format!(
                "{root:?} + {source:?}: {got:?}, Terser {expected:?}"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} differ:\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}

//! `-o spidermonkey` and `-p spidermonkey` against what Terser 5.51.4 printed and wrote.
//! `fixtures/spidermonkey_cli.jsonl` (`scripts/check-spidermonkey-fixtures.mjs`) holds snippets, their
//! acorn trees, and for each option set the ESTree JSON Terser printed for `-o spidermonkey` and the
//! code it wrote for the acorn tree with `-p spidermonkey`; `null` is a run that failed in Terser.
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

fn run(dir: &PathBuf, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_terser"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run terser");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn spidermonkey_trees_in_and_out_match_terser() {
    let path = format!(
        "{}/tests/fixtures/spidermonkey_cli.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("fixture");
    let cases: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("line"))
        .collect();
    assert!(cases.len() >= 15);
    let dir = std::env::temp_dir().join(format!("terser-rs-moz-{}", std::process::id()));
    let mut failures = Vec::new();
    let mut checked = 0;
    for (n, case) in cases.iter().enumerate() {
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("a.js"), case["source"].as_str().unwrap()).unwrap();
        if let Some(ast) = case["ast"].as_str() {
            std::fs::write(dir.join("ast.json"), ast).unwrap();
        }
        for r in case["runs"].as_array().unwrap() {
            let extra: Vec<&str> = r["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect();
            let mut args = vec!["a.js", "-o", "spidermonkey"];
            args.extend(&extra);
            let (ok, out) = run(&dir, &args);
            checked += 1;
            match r["spidermonkey"].as_str() {
                Some(expected) if !ok || out != expected => {
                    failures.push(format!("case {n} -o spidermonkey {extra:?}"))
                }
                None if ok => {
                    failures.push(format!("case {n} -o spidermonkey {extra:?}: Terser fails"))
                }
                _ => {}
            }
            if case["ast"].is_string() {
                let mut args = vec!["ast.json", "-p", "spidermonkey"];
                args.extend(&extra);
                let (ok, code) = run(&dir, &args);
                checked += 1;
                match r["code"].as_str() {
                    Some(expected) if !ok || code != expected => {
                        failures.push(format!("case {n} -p spidermonkey {extra:?}"))
                    }
                    // Terser throws `Cannot read properties of null (reading 'definition')` for an
                    // anonymous `export default class {}` with `-m`; the port does not
                    None if ok && !extra.contains(&"-m") => {
                        failures.push(format!("case {n} -p spidermonkey {extra:?}: Terser fails"))
                    }
                    _ => {}
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(checked >= 80);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

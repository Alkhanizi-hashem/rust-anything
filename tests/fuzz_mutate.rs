//! `fuzz` on parameters the generator cannot type. An `any` parameter is drawn from nine fixed
//! values, so a second round found nothing new; the cases are now also made by mutating the
//! recorded ones. The unit here is a Python function whose stand-in port is wrong only for a
//! list of three or more items, which no generated value is and a mutated one often is.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use rust_anything::fuzz::{self, FuzzOptions};
use rust_anything::harness::{self, RecordOptions};
use rust_anything::mutate::{Mutator, mutate_args, mutate_value};
use serde_json::{Value, json};

const ORIGINAL: &str = r#"def classify(value):
    if isinstance(value, list):
        return "list:" + str(len(value))
    if isinstance(value, dict):
        return "dict:" + str(len(value))
    return "other"
"#;

/// Counts at most two items of a list.
const PORT: &str = r#"def classify(value):
    if isinstance(value, list):
        return "list:" + str(min(len(value), 2))
    if isinstance(value, dict):
        return "dict:" + str(len(value))
    return "other"
"#;

fn unit(name: &str) -> (PathBuf, PathBuf) {
    let repo = std::env::temp_dir().join(format!(
        "rust-anything-mutate-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&repo);
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("shapes.py"), ORIGINAL).unwrap();
    std::fs::write(
        repo.join("inputs.jsonl"),
        concat!(
            r#"{"fn": "classify", "args": [["a", "b"]]}"#,
            "\n",
            r#"{"fn": "classify", "args": [{"k": 1}]}"#,
            "\n",
            r#"{"fn": "classify", "args": ["text"]}"#,
            "\n",
        ),
    )
    .unwrap();
    let dir = common::bridge_python_unit(&repo, "shapes.py", "shapes-rs", PORT);
    common::mark_built(&dir);
    harness::record(&RecordOptions {
        crate_dir: &dir,
        count: 1,
        inputs: Some(&repo.join("inputs.jsonl")),
        module: None,
        resolve_from: None,
        node_args: &[],
        sandbox: false,
    })
    .unwrap();
    (repo, dir)
}

fn fuzz_with(dir: &Path, seed: u64, seeds: Option<u64>) -> fuzz::FuzzOutcome {
    fuzz::fuzz(&FuzzOptions {
        crate_dir: dir,
        cases: 60,
        seed: Some(seed),
        seeds,
        time: None,
        keep: None,
        resolve_from: None,
        node_args: &[],
    })
    .unwrap()
}

#[test]
fn mutated_recorded_arguments_find_what_the_generator_could_not() {
    if common::python().is_none() {
        return;
    }
    let (repo, dir) = unit("find");
    let manifest = rust_anything::bridge::Manifest::load(&dir).unwrap();
    assert_eq!(
        rust_anything::bridge::param_type(&manifest.exports[0].params[0]),
        rust_anything::bridge::RType::Json,
        "the untyped parameter is JSON-typed: {:?}",
        manifest.exports[0].params
    );
    let before = std::fs::read_to_string(dir.join(harness::CASES)).unwrap();

    let found = fuzz_with(&dir, 11, None);
    assert!(found.mutated > 0, "{found:?}");
    assert!(found.failed > 0, "{found:?}");
    let long = |m: &Value| m["args"][0].as_array().is_some_and(|a| a.len() >= 3);
    assert!(
        found.mismatches.iter().all(long),
        "only a list of three or more differs: {:?}",
        found.mismatches
    );
    assert_eq!(found.seeds, [11]);
    assert_eq!(
        std::fs::read_to_string(dir.join(harness::CASES)).unwrap(),
        before,
        "the recording is left as it was"
    );

    // The same seed replays.
    let again = fuzz_with(&dir, 11, None);
    assert_eq!((again.cases, again.failed), (found.cases, found.failed));
    assert_eq!(again.mismatches, found.mismatches);
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn seeds_count_up_and_are_printed() {
    if common::python().is_none() {
        return;
    }
    let (repo, dir) = unit("seeds");
    let three = fuzz_with(&dir, 40, Some(3));
    assert_eq!(three.seeds, [40, 41, 42]);
    assert_eq!(three.rounds, 3);
    let one = fuzz_with(&dir, 40, None);
    assert!(three.cases > one.cases, "more seeds, more cases");
    assert_eq!(
        fuzz::seeds_line(&three),
        "Seeds 40 to 42 (replay with --seed 40 --seeds 3)"
    );
    assert_eq!(fuzz::seeds_line(&one), "Seed 40 (replay with --seed 40)");

    // And on the command line.
    let out = Command::new(env!("CARGO_BIN_EXE_rust-anything"))
        .args(["fuzz", "--seed", "40", "--seeds", "2", "--cases", "20"])
        .arg(&dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.contains("Seeds 40 to 41 (replay with --seed 40 --seeds 2)"),
        "{said}"
    );
    assert!(
        said.contains("made by mutating recorded arguments"),
        "{said}"
    );
    let zero = Command::new(env!("CARGO_BIN_EXE_rust-anything"))
        .args(["fuzz", "--seeds", "0"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(!zero.status.success());
    let _ = std::fs::remove_dir_all(repo);
}

#[test]
fn mutations_keep_the_kind_of_each_value() {
    let mut m = Mutator::new(3);
    let samples = [
        json!(7),
        json!(-2.5),
        json!("héllo"),
        json!(true),
        json!([1, 2, 3]),
        json!({"a": 1, "b": [true]}),
        json!({"$num": "NaN"}),
        json!({"$undefined": true}),
        Value::Null,
    ];
    let kind = |v: &Value| match v {
        Value::Object(o) if o.len() == 1 && o.keys().next().unwrap().starts_with('$') => "marker",
        Value::Number(n) if n.is_i64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "string",
        Value::Bool(_) => "bool",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::Null => "null",
    };
    for sample in &samples {
        for _ in 0..200 {
            let out = mutate_value(sample, &mut m);
            assert_eq!(kind(&out), kind(sample), "{sample} became {out}");
        }
    }
    // Something changes for the kinds that can change.
    for sample in &samples[..7] {
        assert!(
            (0..50).any(|_| mutate_value(sample, &mut m) != *sample),
            "{sample} never changed"
        );
    }
    // The same seed, the same mutations.
    let run = |seed| {
        let mut m = Mutator::new(seed);
        (0..20)
            .map(|_| mutate_value(&json!({"a": [1, "x"]}), &mut m))
            .collect::<Vec<_>>()
    };
    assert_eq!(run(5), run(5));
    assert_ne!(run(5), run(6));
}

#[test]
fn arguments_are_swapped_or_taken_from_other_cases_only_where_allowed() {
    let mut m = Mutator::new(9);
    let args = [json!("left"), json!(["right"])];
    let other = [json!("elsewhere"), json!([])];
    let pool: Vec<&[Value]> = vec![&args, &other];

    let never = |_: usize, _: usize| false;
    let always = |_: usize, _: usize| true;
    let mut swapped = false;
    let mut crossed = false;
    for _ in 0..300 {
        let out = mutate_args(&args, &pool, &always, &mut m).unwrap();
        assert_eq!(out.len(), 2);
        swapped |= out == [json!(["right"]), json!("left")];
        crossed |= out[0] == "elsewhere" || out[1] == json!([]);
        let blocked = mutate_args(&args, &pool, &never, &mut m).unwrap();
        assert_ne!(
            blocked,
            [json!(["right"]), json!("left")],
            "swap is not allowed"
        );
    }
    assert!(swapped, "arguments get swapped");
    assert!(crossed, "arguments come from other recorded cases");
    assert!(mutate_args(&[], &pool, &always, &mut m).is_none());
}

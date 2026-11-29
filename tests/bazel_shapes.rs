//! Shapes found porting Bazel's Java: a repository with no root manifest, a unit that takes an
//! `Iterable`, and a source tree where other files do not compile.

mod common;

use std::path::{Path, PathBuf};

use rust_anything::harness::{self, DiffOptions, RecordOptions};
use rust_anything::lang::Lang;
use rust_anything::{analyze, bridge};

fn fresh(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "rust-anything-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Bazel: a `pyproject.toml` at the top, Java under `src/main/java`, and the only Gradle build
/// script in a vendored folder, shorter than the paths of the sources.
fn bazel_like() -> PathBuf {
    let root = fresh("bazel-like");
    write(&root, "pyproject.toml", "[project]\nname = \"x\"\n");
    write(
        &root,
        "third_party/java/a/b/c/buildscripts/build.gradle",
        "plugins { id 'java' }\n",
    );
    write(
        &root,
        "src/main/java/p/Spell.java",
        "package p;\n\
         public final class Spell {\n\
           public static int longest(String first, Iterable<String> rest) {\n\
             int n = first.length();\n\
             for (String s : rest) { n = Math.max(n, s.length()); }\n\
             return n;\n\
           }\n\
         }\n",
    );
    // Part of the same tree, but not something a unit needs, and not valid here.
    write(
        &root,
        "src/main/java/p/Newer.java",
        "package p;\nclass Newer { int f(Object o) { return switch (o) { case String _ -> 1; default -> 0; }; } }\n",
    );
    root
}

#[test]
fn a_repository_with_one_nested_manifest_is_analyzed_not_a_panic() {
    let root = bazel_like();
    let report = analyze::analyze_lang(&root, Lang::Java).unwrap();
    assert!(
        report.units.iter().any(|u| u.id == "src/main/java/p/"),
        "units: {:?}",
        report.units.iter().map(|u| &u.id).collect::<Vec<_>>()
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_package_named_build_under_src_is_read_but_a_build_output_folder_is_not() {
    let root = fresh("build-package");
    write(
        &root,
        "src/main/java/com/x/build/lib/Util.java",
        "package com.x.build.lib;\npublic final class Util { public static int two() { return 2; } }\n",
    );
    write(
        &root,
        "build/generated/Gen.java",
        "package gen;\npublic final class Gen { public static int one() { return 1; } }\n",
    );
    let report = analyze::analyze_lang(&root, Lang::Java).unwrap();
    let ids: Vec<&String> = report.units.iter().map(|u| &u.id).collect();
    assert!(
        ids.iter().any(|id| id.contains("com/x/build/lib")),
        "units: {ids:?}"
    );
    assert!(
        !ids.iter().any(|id| id.contains("generated")),
        "units: {ids:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_iterable_parameter_is_bridged_and_recorded_without_compiling_the_whole_tree() {
    let root = bazel_like();
    let out = root.join("port");
    bridge::bridge(&bridge::Options {
        root: &root,
        unit: "src/main/java/p/Spell.java",
        kind: None,
        out: Some(out.clone()),
        name: Some("spell-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: Some(Lang::Java),
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap();
    let wrapper =
        std::fs::read_to_string(out.join("java/rustanything/SpellRsNative.java")).unwrap();
    assert!(
        wrapper.contains("RustAnythingWire.listOf("),
        "an Iterable has no size(): {wrapper}"
    );
    if common::have("javac") {
        // `Newer.java` needs Java 22 and is not a dependency of the unit: record compiles the
        // unit and what it uses, and leaves the rest of the tree alone.
        let cases = root.join("inputs.jsonl");
        std::fs::write(
            &cases,
            "{\"fn\":\"longest\",\"args\":[\"ab\",[\"abc\",\"a\"]]}\n",
        )
        .unwrap();
        harness::record(&RecordOptions {
            crate_dir: &out,
            count: 1,
            inputs: Some(&cases),
            module: None,
            resolve_from: None,
            node_args: &[],
            sandbox: false,
        })
        .unwrap();
        let recorded = std::fs::read_to_string(out.join("cases.jsonl")).unwrap();
        assert!(recorded.contains("\"ok\":3"), "{recorded}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_class_that_keeps_an_overload_still_has_it_in_the_wrapper() {
    let root = fresh("kept-overload");
    write(
        &root,
        "src/main/java/p/Text.java",
        "package p;\n\
         public final class Text {\n\
           private static final String DASH = \"-\";\n\
           private Text() {}\n\
           /** Kept: overloaded. */\n\
           public static String pad(String s) { return DASH + s; }\n\
           public static String pad(String s, int n) { return DASH.repeat(n) + s; }\n\
           public static String upper(String s) { return s.toUpperCase(); }\n\
         }\n",
    );
    let out = root.join("port");
    bridge::bridge(&bridge::Options {
        root: &root,
        unit: "src/main/java/p/Text.java",
        kind: None,
        out: Some(out.clone()),
        name: Some("text-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: Some(Lang::Java),
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap();
    let wrapper = std::fs::read_to_string(out.join("java/p/Text.java")).unwrap();
    assert!(
        wrapper.contains("pad(String s, int n)") && wrapper.contains("DASH.repeat(n)"),
        "the overloads stay as they were: {wrapper}"
    );
    assert!(
        wrapper.contains("rustanything.TextRsNative.call_upper(s)"),
        "the ported function calls Rust: {wrapper}"
    );
    assert!(
        !wrapper.contains("s.toUpperCase()"),
        "the ported body is gone: {wrapper}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_wrapper_that_imports_another_class_of_the_repository_is_diffed() {
    if !common::have("javac") || !common::have("cargo") {
        return;
    }
    let root = fresh("wrapper-imports");
    write(
        &root,
        "src/main/java/p/Marks.java",
        "package p;\npublic final class Marks { public static final String QUOTE = \"'\"; }\n",
    );
    write(
        &root,
        "src/main/java/p/Text.java",
        "package p;\n\
         import p.Marks;\n\
         public final class Text {\n\
           private Text() {}\n\
           public static String pad(String s) { return Marks.QUOTE + s; }\n\
           public static String pad(String s, int n) { return Marks.QUOTE.repeat(n) + s; }\n\
           public static String upper(String s) { return s.toUpperCase(); }\n\
         }\n",
    );
    let out = root.join("port");
    bridge::bridge(&bridge::Options {
        root: &root,
        unit: "src/main/java/p/Text.java",
        kind: None,
        out: Some(out.clone()),
        name: Some("text-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: Some(Lang::Java),
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap();
    let port = out.join("src/port.rs");
    let text = std::fs::read_to_string(&port).unwrap();
    let start = text.find("pub fn upper").unwrap();
    let mut rewritten = text[..start].to_string();
    rewritten.push_str(
        "pub fn upper(s: String) -> Result<String, String> {\n    Ok(s.to_uppercase())\n}\n",
    );
    std::fs::write(&port, rewritten).unwrap();
    let cases = root.join("inputs.jsonl");
    std::fs::write(&cases, "{\"fn\":\"upper\",\"args\":[\"abc\"]}\n").unwrap();
    harness::record(&RecordOptions {
        crate_dir: &out,
        count: 1,
        inputs: Some(&cases),
        module: None,
        resolve_from: None,
        node_args: &[],
        sandbox: false,
    })
    .unwrap();
    harness::build(&out).unwrap();
    // `Text.java` of the crate imports `p.Marks`, which is only in the repository.
    let outcome = harness::diff(&DiffOptions {
        crate_dir: &out,
        module: None,
        ignore_key_order: false,
        node_args: &[],
        float_tolerance: None,
    })
    .unwrap();
    assert!(outcome.mismatches.is_empty(), "{:?}", outcome.mismatches);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_class_found_only_by_compiling_the_folder_is_recorded_without_the_whole_tree() {
    if !common::have("javac") {
        return;
    }
    // `Helper` is declared in `Other.java`: javac cannot find it on the source path by name (what
    // annotation-processed classes such as AutoValue's look like), but compiles it with its folder.
    let root = fresh("folder-compile");
    write(
        &root,
        "src/main/java/p/Other.java",
        "package p;\nfinal class Other { static int one() { return 1; } }\nclass Helper { static int two() { return 2; } }\n",
    );
    write(
        &root,
        "src/main/java/p/Text.java",
        "package p;\npublic final class Text { private Text() {} public static int three() { return Helper.two() + Other.one(); } }\n",
    );
    // Not valid here, and not needed: the whole-tree fallback would fail on it.
    write(
        &root,
        "src/main/java/q/Newer.java",
        "package q;\nclass Newer { int f(Object o) { return switch (o) { case String _ -> 1; default -> 0; }; } }\n",
    );
    let out = root.join("port");
    bridge::bridge(&bridge::Options {
        root: &root,
        unit: "src/main/java/p/Text.java",
        kind: None,
        out: Some(out.clone()),
        name: Some("text-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: Some(Lang::Java),
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })
    .unwrap();
    let cases = root.join("inputs.jsonl");
    std::fs::write(&cases, "{\"fn\":\"three\",\"args\":[]}\n").unwrap();
    harness::record(&RecordOptions {
        crate_dir: &out,
        count: 1,
        inputs: Some(&cases),
        module: None,
        resolve_from: None,
        node_args: &[],
        sandbox: false,
    })
    .unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}

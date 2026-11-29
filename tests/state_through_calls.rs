use std::path::{Path, PathBuf};

use rust_anything::lang::{Lang, OVERLOADED};
use rust_anything::{analyze, bridge};

const CONFIG: &str = r#"package mini;

public final class Config {
    private static Config sInstance;
    private final String locale, visitor;
    private Config(String locale, String visitor) { this.locale = locale; this.visitor = visitor; }
    public static Config instance() {
        if (sInstance == null) sInstance = new Config("en", "visitor-1");
        return sInstance;
    }
    public String getLocale() { return locale; }
    public String getVisitor() { return visitor; }
}
"#;

const QUERY: &str = r#"package mini;

public final class Query {
    private Query() { }

    public static String getContinuationQuery(String nextPageKey) {
        String continuation = String.format("\"continuation\":\"%s\"", nextPageKey);
        return "{\"context\":{\"client\":{\"hl\":\"" + Config.instance().getLocale()
                + "\",\"visitorData\":\"" + Config.instance().getVisitor() + "\"}}," + continuation + "}";
    }
}
"#;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "rust-anything-state-through-calls-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    root
}

/// Bridges `unit` of `lang` and returns the bridged export names and the kept names with their reasons.
fn bridge_unit(lang: Lang, root: &Path, unit: &str) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let out = root.join("port");
    let outcome = bridge::bridge(&bridge::Options {
        root,
        unit,
        kind: None,
        out: Some(out.clone()),
        name: Some("mini-rs".into()),
        force: false,
        keep: Vec::new(),
        lang: Some(lang),
        batch: Vec::new(),
        as_json: Vec::new(),
        allocator: Default::default(),
    })?;
    let manifest = bridge::Manifest::load(&out)?;
    Ok((
        outcome.exports,
        manifest
            .js_only
            .into_iter()
            .map(|j| format!("{}: {}", j.name, j.reason))
            .collect(),
    ))
}

#[test]
fn a_function_that_reaches_app_state_through_another_stays_in_java() {
    let root = project(
        "repro",
        &[("mini/Config.java", CONFIG), ("mini/Query.java", QUERY)],
    );
    let err = bridge_unit(Lang::Java, &root, "mini")
        .unwrap_err()
        .to_string();
    let report = analyze::analyze_lang(&root, Lang::Java).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(err.contains("instance (uses the class `Config`)"), "{err}");
    assert!(
        err.contains("getContinuationQuery (reads app state (`Config.instance`))"),
        "{err}"
    );
    let unit = report
        .units
        .iter()
        .find(|u| u.id.trim_end_matches('/') == "mini")
        .unwrap();
    assert_eq!(unit.bridgeable, 0);
}

#[test]
fn the_chain_is_followed_and_the_pure_rest_is_bridged() {
    let query = r#"package mini;

public final class Query {
    public static String getContinuationQuery(String nextPageKey) {
        return Config.instance().getLocale() + nextPageKey;
    }
    public static String page(String key) { return "page:" + getContinuationQuery(key); }
    public static int twice(int n) { return n * 2; }
}
"#;
    let root = project(
        "chain",
        &[("mini/Config.java", CONFIG), ("mini/Query.java", query)],
    );
    let result = bridge_unit(Lang::Java, &root, "mini");
    std::fs::remove_dir_all(&root).unwrap();
    let (exports, kept) = result.unwrap();
    assert_eq!(exports, ["twice"]);
    assert_eq!(
        kept,
        [
            "instance: uses the class `Config`",
            "getContinuationQuery: reads app state (`Config.instance`)",
            "page: calls `getContinuationQuery`, which reads app state (`Config.instance`)",
        ]
    );
}

#[test]
fn a_call_to_a_function_kept_for_its_signature_alone_does_not_keep_the_caller() {
    let source = r#"package mini;

public final class Pad {
    public static String pad(String s, int n) { return s; }
    public static String pad(String s) { return pad(s, 8); }
    public static String title(String s) { return pad(s).toUpperCase(); }
}
"#;
    let root = project("overload", &[("mini/Pad.java", source)]);
    let result = bridge_unit(Lang::Java, &root, "mini");
    std::fs::remove_dir_all(&root).unwrap();
    let (exports, kept) = result.unwrap();
    assert_eq!(exports, ["title"]);
    assert_eq!(kept, [format!("pad: {OVERLOADED}")]);
}

#[test]
fn a_kotlin_function_that_reaches_an_object_through_another_stays_in_kotlin() {
    let config = "package mini\n\nclass Config(val locale: String)\n\nobject Settings {\n    \
                  @JvmStatic\n    fun instance(): Config { return Config(\"en\") }\n}\n";
    let query = "package mini\n\nfun continuationQuery(key: String): String {\n    \
                 return Settings.instance().locale + key\n}\n\n\
                 fun twice(n: Int): Int {\n    return n * 2\n}\n";
    let root = project(
        "kotlin",
        &[("mini/Config.kt", config), ("mini/Query.kt", query)],
    );
    let result = bridge_unit(Lang::Kotlin, &root, "mini");
    std::fs::remove_dir_all(&root).unwrap();
    let (exports, kept) = result.unwrap();
    assert_eq!(exports, ["twice"]);
    assert_eq!(
        kept,
        [
            "instance: uses the class `Config`",
            "continuationQuery: reads app state (`Settings.instance`)",
        ]
    );
}

const LOCALE_MANAGER: &str = r#"package mini.common;

public final class LocaleManager {
    private static LocaleManager sInstance;
    public static LocaleManager instance() {
        if (sInstance == null) sInstance = new LocaleManager();
        return sInstance;
    }
    public String getLanguage() { return "en"; }
}
"#;

const APP_SERVICE: &str = r#"package mini.common;

public final class AppService {
    private static final AppService INSTANCE = new AppService();
    public static AppService getInstance() { return INSTANCE; }
    public String getVisitorData() { return "visitor-1"; }
}
"#;

#[test]
fn a_function_that_reads_a_singleton_of_another_unit_stays_in_java() {
    let query = r#"package mini.search;

import mini.common.AppService;
import mini.common.LocaleManager;

public final class Query {
    public static String getContinuationQuery(String nextPageKey) {
        String continuation = String.format("\"continuation\":\"%s\"", nextPageKey);
        return LocaleManager.instance().getLanguage() + continuation;
    }
    public static String visitor(String key) { return AppService.getInstance().getVisitorData() + key; }
    public static String page(String key) { return "page:" + getContinuationQuery(key); }
    public static int twice(int n) { return n * 2; }
}
"#;
    let root = project(
        "singleton",
        &[
            ("mini/common/LocaleManager.java", LOCALE_MANAGER),
            ("mini/common/AppService.java", APP_SERVICE),
            ("mini/search/Query.java", query),
        ],
    );
    let result = bridge_unit(Lang::Java, &root, "mini/search");
    let readme = std::fs::read_to_string(root.join("port/README.md")).unwrap_or_default();
    let report = analyze::analyze_lang(&root, Lang::Java).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    let (exports, kept) = result.unwrap();
    assert_eq!(exports, ["twice"]);
    assert_eq!(
        kept,
        [
            "getContinuationQuery: reads app state (`LocaleManager.instance`)",
            "visitor: reads app state (`AppService.getInstance`)",
            "page: calls `getContinuationQuery`, which reads app state (`LocaleManager.instance`)",
        ]
    );
    assert!(readme.contains("## Kept in Java"), "{readme}");
    assert!(
        readme.contains(
            "- `getContinuationQuery` (`mini/search/Query.java:7`): reads app state \
             (`LocaleManager.instance`)"
        ),
        "{readme}"
    );
    let unit = report
        .units
        .iter()
        .find(|u| u.id.trim_end_matches('/') == "mini/search")
        .unwrap();
    assert_eq!(unit.bridgeable, 1);
    let state = unit
        .risks
        .iter()
        .find(|r| r.risk == rust_anything::risks::Risk::AppState)
        .expect("the plan lists app state");
    assert_eq!(state.count, 2, "{:?}", unit.risks);
}

#[test]
fn a_function_that_reads_a_static_field_that_changes_stays_in_java() {
    let counter = r#"package mini;

public final class Counter {
    private static int sCount;
    private static final int LIMIT = 10;
    public static int next() { return ++sCount; }
    public static int peek() { return Counter.sCount; }
    public static int limit(int n) { return Math.min(n, LIMIT); }
    public static int shadow(int sCount) { return sCount + 1; }
    public static long now() { return System.currentTimeMillis(); }
    public static String stamped(String key) { return key + now(); }
}
"#;
    let root = project("static-field", &[("mini/Counter.java", counter)]);
    let result = bridge_unit(Lang::Java, &root, "mini");
    std::fs::remove_dir_all(&root).unwrap();
    let (exports, kept) = result.unwrap();
    assert_eq!(exports, ["limit", "shadow"]);
    assert_eq!(
        kept,
        [
            "next: reads app state (the static field `sCount`)",
            "peek: reads app state (the static field `sCount`)",
            "now: reads the clock (`System.currentTimeMillis`)",
            "stamped: calls `now`, which reads the clock (`System.currentTimeMillis`)",
        ]
    );
}

#[test]
fn a_kotlin_function_that_reads_a_singleton_of_another_unit_stays_in_kotlin() {
    let query = "package mini.search\n\nimport mini.common.LocaleManager\n\n\
                 fun continuationQuery(key: String): String {\n    \
                 return LocaleManager.getInstance().language + key\n}\n\n\
                 fun twice(n: Int): Int {\n    return n * 2\n}\n";
    let root = project(
        "kotlin-singleton",
        &[
            ("mini/common/LocaleManager.java", LOCALE_MANAGER),
            ("mini/search/Query.kt", query),
        ],
    );
    let result = bridge_unit(Lang::Kotlin, &root, "mini/search");
    std::fs::remove_dir_all(&root).unwrap();
    let (exports, kept) = result.unwrap();
    assert_eq!(exports, ["twice"]);
    assert_eq!(
        kept,
        ["continuationQuery: reads app state (`LocaleManager.getInstance`)"]
    );
}

#[test]
fn a_call_to_a_function_that_returns_an_object_names_the_chain() {
    let query = r#"package mini;

public final class Query {
    public static Config load() { return null; }
    public static String locale(String key) { return load().getLocale() + key; }
}
"#;
    let root = project(
        "returns-object",
        &[("mini/Config.java", CONFIG), ("mini/Query.java", query)],
    );
    let err = bridge_unit(Lang::Java, &root, "mini")
        .unwrap_err()
        .to_string();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(
        err.contains("locale (calls `load`, which uses the class `Config`)"),
        "{err}"
    );
}

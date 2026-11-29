//! A process that minifies many inputs must not grow: the scope graph is cycles of `Rc`s, which the
//! JavaScript leaves to its garbage collector, and `minify` takes it apart once the code is printed
//! (docs/pitfalls.md). Reads the resident size from /proc, so it checks nothing off Linux.
use std::cell::RefCell;
use std::rc::Rc;
use terser_core::jsvalue::{JsValue, Obj, json_parse};
use terser_core::minify::{Files, minify};

fn rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[test]
fn minifying_many_inputs_does_not_grow_the_process() {
    let Some(start) = rss_kb() else { return };
    let mut source = String::new();
    for i in 0..300 {
        source.push_str(&format!(
            "function f{i}(a, b) {{ var t = a + b; if (t > {i}) {{ return g{i}(t, [1, 2, 3].map(function (x) {{ return x * a; }})); }} label: for (var k = 0; k < b; k++) {{ continue label; }} return t; }}\nfunction g{i}(x, y) {{ return {{ x: x, y: y, z: f{i} }}; }}\nvar v{i} = f{i}(1, 2) + g{i}(3, [4]).x;\n"
        ));
    }
    let options = json_parse(r#"{"compress":{"passes":2},"mangle":true}"#).expect("options");
    let run = || {
        let mut files = Obj::new();
        files.define("a.js", JsValue::str(&source));
        let r = minify(
            Files::Sources(Rc::new(RefCell::new(files))),
            &options,
            false,
        );
        assert!(r.error.is_none() && r.code.is_some());
    };
    // the first runs size the allocator's pools
    for _ in 0..3 {
        run();
    }
    let before = rss_kb().unwrap_or(start);
    for _ in 0..15 {
        run();
    }
    let grown = rss_kb().unwrap_or(before).saturating_sub(before);
    assert!(
        grown < 20 * 1024,
        "15 more runs grew the process by {} MB ({} KB of source each)",
        grown / 1024,
        source.len() / 1024
    );
}

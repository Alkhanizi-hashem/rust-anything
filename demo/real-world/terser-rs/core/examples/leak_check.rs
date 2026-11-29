//! `leak_check <file> <n>`: `minify` on the same file `n` times in one process, printing the resident
//! memory (from /proc) every tenth of the way. A process that compresses many inputs should not grow.
use std::cell::RefCell;
use std::rc::Rc;
use terser_core::jsvalue::{JsValue, Obj, json_parse};
use terser_core::minify::{Files, minify};

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|n| n.parse().ok()))
        })
        .unwrap_or(0)
}

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let n: usize = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(100);
    let text = std::fs::read_to_string(path).expect("read");
    let spec = std::env::args()
        .nth(3)
        .unwrap_or_else(|| r#"{"compress":{"passes":2},"mangle":true}"#.into());
    let options = json_parse(&spec).expect("options");
    for i in 0..n {
        let mut files = Obj::new();
        files.define("a.js", JsValue::str(&text));
        let r = minify(
            Files::Sources(Rc::new(RefCell::new(files))),
            &options,
            false,
        );
        assert!(r.error.is_none() && r.code.is_some());
        if i % (n / 10).max(1) == 0 {
            println!("{i:6} rss {} MB", rss_kb() / 1024);
        }
    }
    println!("{n:6} rss {} MB", rss_kb() / 1024);
}

//! Runtime checks shared by the integration tests.
//!
//! A test whose runtime is missing is skipped with a note, unless `RUST_ANYTHING_REQUIRE` names
//! that runtime (comma-separated: `node,python3,go,ruby,java`): then the test fails, so CI notices
//! when a language suite stops running. `java` covers `javac` too.

#![allow(dead_code)]

use std::process::Command;

fn required(runtime: &str) -> bool {
    let runtime = if runtime == "javac" { "java" } else { runtime };
    std::env::var("RUST_ANYTHING_REQUIRE").is_ok_and(|list| {
        list.split(',')
            .any(|r| r.trim().eq_ignore_ascii_case(runtime))
    })
}

fn runs(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn version_args(program: &str) -> &'static [&'static str] {
    match program {
        "go" => &["version"],
        "java" | "javac" | "kotlinc" => &["-version"],
        _ => &["--version"],
    }
}

fn missing(runtime: &str, why: &str) -> bool {
    assert!(
        !required(runtime),
        "{runtime} is required (RUST_ANYTHING_REQUIRE) but {why}"
    );
    eprintln!("skipped: {runtime} {why}");
    false
}

/// Whether `program` runs; skips (or, when required, fails) the test when it does not.
pub fn have(program: &str) -> bool {
    runs(program, version_args(program)) || missing(program, "was not found")
}

/// Whether `program args` succeeds, for runtimes that need more than to exist (a minimum version).
pub fn have_with(program: &str, args: &[&str], need: &str) -> bool {
    runs(program, args) || missing(program, need)
}

/// Ruby 3 or newer, which a test that builds a magnus/rb-sys extension needs: macOS's system
/// Ruby is 2.6, and rb-sys does not build on it.
pub fn have_ruby_3() -> bool {
    have_with(
        "ruby",
        &["-e", "exit(RUBY_VERSION.to_i >= 3 ? 0 : 1)"],
        "3 or newer was not found",
    )
}

/// `python3`, else `python` (Windows installs only the latter); required as `python3` or `python`.
pub fn python() -> Option<&'static str> {
    if let Some(found) = ["python3", "python"]
        .into_iter()
        .find(|p| runs(p, &["--version"]))
    {
        return Some(found);
    }
    if required("python") {
        missing("python", "was not found");
    }
    missing("python3", "was not found");
    None
}

/// Marks a bridged crate as built for tests that swap the compiled module for a stand-in.
///
/// `diff`, `bench` and `fuzz` stop before starting node or python when the crate has no built
/// library; the stand-in replaces it, so an empty file sits where that check looks.
pub fn mark_built(crate_dir: &std::path::Path) {
    use rust_anything::bridge::{Kind, Manifest};
    let manifest = Manifest::load(crate_dir).unwrap();
    let lib = manifest.lib_name();
    match manifest.kind {
        Kind::Napi => std::fs::write(crate_dir.join(format!("{lib}.node")), "").unwrap(),
        Kind::Wasm => {
            std::fs::create_dir_all(crate_dir.join("pkg")).unwrap();
            std::fs::write(crate_dir.join("pkg").join(format!("{lib}.js")), "").unwrap();
        }
        Kind::Pyo3 => {
            let package = crate_dir.join("python").join(&lib);
            std::fs::create_dir_all(&package).unwrap();
            let native = if cfg!(windows) {
                "_native.pyd"
            } else {
                "_native.abi3.so"
            };
            std::fs::write(package.join(native), "").unwrap();
        }
        _ => {}
    }
}

/// A loopback port for a test that fixes the port itself, taken from 20000 to 29999. Every
/// common ephemeral range starts higher (Linux 32768, macOS and Windows 49152), so a listener
/// that binds port 0 elsewhere in the run is never handed one of these, which `free_port()`
/// cannot promise: its port is free again the moment it returns (#963). Each call gives a port
/// no earlier call in this process gave, and checks it is free on both loopbacks.
#[allow(dead_code)]
pub fn fixed_port() -> u16 {
    use std::net::{Ipv6Addr, SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let base = 20_000 + (std::process::id() % 100) as u16 * 100;
    for _ in 0..10_000 {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = 20_000 + (base - 20_000 + n) % 10_000;
        let v4 = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)));
        let v6 = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port)));
        if v4.is_ok() && !matches!(&v6, Err(e) if e.kind() == std::io::ErrorKind::AddrInUse) {
            return port;
        }
    }
    panic!("no free loopback port between 20000 and 29999");
}

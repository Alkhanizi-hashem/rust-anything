//! `cargo run --example roundtrip < ast.json`: reads a dump and writes it back; the two must be equal.
use std::io::Read;
fn main() {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    let n = terser_core::astjson::node_from_json(&v);
    println!("{}", terser_core::astjson::node_to_json(&n));
}

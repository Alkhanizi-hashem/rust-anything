//! Reads `value size` lines (check/nums.mjs) and compares `size` of an `AST_Number`.
use terser_core::size::size;
use terser_core::{Kind, Node, Prop, Val};
fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let (mut n, mut bad) = (0, 0);
    for l in text.lines() {
        let (v, want) = l.split_once(' ').unwrap();
        let v: f64 = match v {
            "Infinity" => f64::INFINITY,
            "NaN" => f64::NAN,
            _ => v.parse().unwrap(),
        };
        let node = Node::new(Kind::Number, &[(Prop::value, Val::Num(v))]);
        let got = size(&node, None, None).unwrap();
        let got = if got.is_infinite() {
            "Infinity".to_string()
        } else if got.is_nan() {
            "NaN".into()
        } else {
            got.to_string()
        };
        n += 1;
        if got != want {
            bad += 1;
            if bad < 10 {
                eprintln!("{v:e}: rust {got} js {want}");
            }
        }
    }
    println!("numbers compared {n}, mismatches {bad}");
}

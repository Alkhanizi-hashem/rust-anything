//! `mathcheck <file>`: lines `name hex_x [hex_y] hex_expected` (IEEE-754 bit patterns, `Math.*` of Node
//! as the expectation, see `scripts/check-coverage/covbi/mathgen.mjs`); compares the bits of the Rust
//! functions of `js_math`/`js_ops` and prints, per function, the number of lines and of differences.
//! `-` as the expected value stands for "the evaluator leaves the call alone" (`None`).
use std::collections::BTreeMap;
use terser_core::js_math as m;
use terser_core::js_ops::js_pow;

fn bits(s: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(s, 16).expect("hex"))
}

fn same(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let verbose = std::env::args().any(|a| a == "-v");
    let text = std::fs::read_to_string(path).expect("read");
    let mut stats: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let mut shown: BTreeMap<String, u32> = BTreeMap::new();
    for l in text.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        let name = f[0];
        let want_s = f[f.len() - 1];
        let args: Vec<f64> = f[1..f.len() - 1].iter().map(|s| bits(s)).collect();
        let x = args[0];
        let y = args.get(1).copied().unwrap_or(0.0);
        let got: Option<f64> = match name {
            "exp" => Some(m::exp(x)),
            "expm1" => Some(m::expm1(x)),
            "log" => Some(m::log(x)),
            "log1p" => Some(m::log1p(x)),
            "log2" => Some(m::log2(x)),
            "log10" => Some(m::log10(x)),
            "sinh" => Some(m::sinh(x)),
            "cosh" => Some(m::cosh(x)),
            "tanh" => Some(m::tanh(x)),
            "asinh" => Some(m::asinh(x)),
            "acosh" => Some(m::acosh(x)),
            "atanh" => Some(m::atanh(x)),
            "cbrt" => Some(m::cbrt(x)),
            "atan" => Some(m::atan(x)),
            "atan2" => Some(m::atan2(x, y)),
            "asin" => Some(m::asin(x)),
            "acos" => Some(m::acos(x)),
            "sin" => Some(m::sin(x)),
            "cos" => Some(m::cos(x)),
            "tan" => Some(m::tan(x)),
            "pow" => Some(js_pow(x, y)),
            // fdlibm's own special cases, without the ones `js_pow` takes out first
            "powraw" => Some(m::pow(x, y)),
            "powf" => Some(if y.is_nan() {
                f64::NAN
            } else if y == 0.0 {
                1.0
            } else if (x == 1.0 || x == -1.0) && y.is_infinite() {
                f64::NAN
            } else {
                x.powf(y)
            }),
            "round" => Some(m::round(x)),
            "sign" => Some(m::sign(x)),
            "clz32" => Some(m::clz32(x)),
            "imul" => Some(m::imul(x, y)),
            "fround" => Some(x as f32 as f64),
            "hypot2" => Some(m::hypot(&[x, y])),
            "hypot3" => Some(m::hypot(&[x, y, args[2]])),
            "hypot1" => Some(m::hypot(&[x])),
            "max2" => Some(m::max2(x, y)),
            "min2" => Some(m::min2(x, y)),
            _ => panic!("unknown {name}"),
        };
        let e = stats.entry(name.to_string()).or_default();
        e.0 += 1;
        match (got, want_s) {
            (None, "-") => e.2 += 1,
            (None, _) => {
                e.2 += 1;
            }
            (Some(g), w) => {
                let w = bits(w);
                if !same(g, w) {
                    e.1 += 1;
                    let n = shown.entry(name.to_string()).or_default();
                    if *n < 5 || verbose {
                        *n += 1;
                        eprintln!(
                            "{name}({x:e}, {y:e}): rust {:016x} node {:016x}  ({g:e} vs {w:e})",
                            g.to_bits(),
                            w.to_bits()
                        );
                    }
                }
            }
        }
    }
    let (mut tn, mut td) = (0, 0);
    for (k, (n, d, skipped)) in &stats {
        println!("{k:8} lines {n:8} differ {d:6} left-alone {skipped}");
        tn += n;
        td += d;
    }
    println!("total {tn} differ {td}");
}

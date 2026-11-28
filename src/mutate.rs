//! Fresh inputs for parameters the generator cannot type: mutations of recorded arguments.
//!
//! A parameter typed `unknown`, `any` or `object` (or a Python parameter without a hint) crosses
//! the bridge as JSON, and the generator draws it from nine fixed values: a second `fuzz` round
//! finds nothing new. What the original really takes is what the recording holds, so `fuzz`
//! also derives new inputs from the recorded cases, with mutations that keep each value's kind
//! (a number stays a number, a string a string, an array an array): boundary numbers, empty
//! and doubled strings, empty and nested containers, one argument taken from another recorded
//! case, and two arguments swapped. The same seed gives the same mutations.

use serde_json::{Map, Number, Value};

/// A small deterministic generator (splitmix64), so a seed replays.
pub struct Mutator(u64);

impl Mutator {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }

    /// A number below `n` (0 when `n` is 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        usize::try_from(self.next() >> 33).unwrap_or(0) % n
    }
}

/// Integers that sit on a boundary of a type or of a double: all within what JavaScript holds
/// exactly, so the original and the port are given the same number.
const BOUNDARY_INTS: [i64; 12] = [
    0,
    1,
    -1,
    255,
    256,
    65_535,
    65_536,
    2_147_483_647,
    2_147_483_648,
    -2_147_483_649,
    9_007_199_254_740_991,
    -9_007_199_254_740_991,
];
const BOUNDARY_FLOATS: [f64; 8] = [0.0, 0.5, -0.5, 0.1, 1e21, 1e-7, 1e300, -1e300];
/// What `{"$num": ...}` stands for in the recording's JSON.
const NUM_MARKERS: [&str; 4] = ["NaN", "Infinity", "-Infinity", "-0"];

/// A marker the recording uses for what JSON cannot hold (`undefined`, NaN, bytes, a path).
fn marker(v: &Value) -> Option<&str> {
    let object = v.as_object()?;
    if object.len() != 1 {
        return None;
    }
    object
        .keys()
        .next()
        .map(String::as_str)
        .filter(|k| k.starts_with('$'))
}

fn int(n: i64) -> Value {
    Value::Number(n.into())
}

fn float(x: f64) -> Value {
    Number::from_f64(if x.is_finite() { x } else { 0.0 }).map_or(Value::Null, Value::Number)
}

fn mutate_number(n: &Number, m: &mut Mutator) -> Value {
    if let Some(i) = n.as_i64() {
        let pick = m.below(7);
        return match pick {
            0 => i.checked_add(1).map_or(int(0), int),
            1 => i.checked_sub(1).map_or(int(0), int),
            2 => i.checked_neg().map_or(int(0), int),
            3 => i.checked_mul(2).map_or(int(1), int),
            4 => i.checked_mul(10).map_or(int(1), int),
            _ => int(BOUNDARY_INTS[m.below(BOUNDARY_INTS.len())]),
        };
    }
    if n.is_u64() {
        // Above i64::MAX: no arithmetic, a boundary integer instead.
        return int(BOUNDARY_INTS[m.below(BOUNDARY_INTS.len())]);
    }
    let x = n.as_f64().unwrap_or(0.0);
    match m.below(6) {
        0 => float(-x),
        1 => float(x * 2.0),
        2 => float(x / 2.0),
        3 => float(x + 1.0),
        _ => float(BOUNDARY_FLOATS[m.below(BOUNDARY_FLOATS.len())]),
    }
}

fn mutate_string(s: &str, m: &mut Mutator) -> Value {
    let chars: Vec<char> = s.chars().collect();
    let out = match m.below(10) {
        0 => String::new(),
        1 => format!("{s}{s}"),
        2 => chars[..chars.len() / 2].iter().collect(),
        3 => format!("{s}\u{e9}"),
        4 => format!("{s}\u{1F600}"),
        5 => s.to_uppercase(),
        6 => s.to_lowercase(),
        7 => format!(" {s} "),
        8 => chars.iter().rev().collect(),
        _ => format!("{s}0"),
    };
    Value::String(out)
}

fn mutate_array(items: &[Value], m: &mut Mutator) -> Value {
    if items.is_empty() {
        // An empty array has only one way to grow: with a value of a kind the recording uses.
        return Value::Array(vec![int(0)]);
    }
    let at = m.below(items.len());
    let mut out = items.to_vec();
    match m.below(8) {
        0 => out.clear(),
        1 => {
            out.pop();
        }
        2 => {
            out.remove(0);
        }
        3 => out.push(items[0].clone()),
        4 => out.reverse(),
        5 => out.push(items[items.len() - 1].clone()),
        // Nesting: one element one level deeper.
        6 => out[at] = Value::Array(vec![items[at].clone()]),
        _ => out[at] = mutate_value(&items[at], m),
    }
    Value::Array(out)
}

fn mutate_object(object: &Map<String, Value>, m: &mut Mutator) -> Value {
    if object.is_empty() {
        let mut out = Map::new();
        out.insert("a".into(), Value::String("b".into()));
        return Value::Object(out);
    }
    let keys: Vec<&String> = object.keys().collect();
    let key = keys[m.below(keys.len())].clone();
    let mut out = object.clone();
    match m.below(6) {
        0 => out.clear(),
        1 => {
            out.shift_remove(&key);
        }
        // A copy of one value under a new key.
        2 => {
            out.insert(format!("{key}2"), object[&key].clone());
        }
        // Nesting: one value one level deeper.
        3 => {
            let mut inner = Map::new();
            inner.insert(key.clone(), object[&key].clone());
            out.insert(key, Value::Object(inner));
        }
        4 => {
            let reversed: Vec<(String, Value)> = object
                .iter()
                .rev()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            out = reversed.into_iter().collect();
        }
        _ => {
            let changed = mutate_value(&object[&key], m);
            out.insert(key, changed);
        }
    }
    Value::Object(out)
}

/// One mutation of `v` that keeps its kind. Markers for what JSON cannot hold stay as they are,
/// except a `$num` marker, which becomes another one.
pub fn mutate_value(v: &Value, m: &mut Mutator) -> Value {
    match v {
        Value::Number(n) => mutate_number(n, m),
        Value::String(s) => mutate_string(s, m),
        Value::Bool(b) => Value::Bool(!b),
        Value::Array(items) => mutate_array(items, m),
        Value::Object(o) if marker(v) == Some("$num") => {
            let current = o.get("$num").and_then(Value::as_str).unwrap_or_default();
            let others: Vec<&str> = NUM_MARKERS
                .iter()
                .copied()
                .filter(|n| *n != current)
                .collect();
            let mut out = Map::new();
            out.insert(
                "$num".into(),
                Value::String(others[m.below(others.len())].into()),
            );
            Value::Object(out)
        }
        Value::Object(_) if marker(v).is_some() => v.clone(),
        Value::Object(o) => mutate_object(o, m),
        Value::Null => Value::Null,
    }
}

/// New arguments from a recorded case's: one or two positions mutated, one taken from another
/// recorded case of the function (`pool`), or two swapped when `swappable(i, j)` says their
/// types allow it. `None` when nothing differs from `args`.
pub fn mutate_args(
    args: &[Value],
    pool: &[&[Value]],
    swappable: &dyn Fn(usize, usize) -> bool,
    m: &mut Mutator,
) -> Option<Vec<Value>> {
    if args.is_empty() {
        return None;
    }
    for _ in 0..6 {
        let mut out = args.to_vec();
        match m.below(6) {
            0 if args.len() >= 2 => {
                let i = m.below(args.len());
                let j = (i + 1 + m.below(args.len() - 1)) % args.len();
                if swappable(i, j) {
                    out.swap(i, j);
                }
            }
            1 if !pool.is_empty() => {
                let other = pool[m.below(pool.len())];
                let i = m.below(args.len());
                if let Some(v) = other.get(i) {
                    out[i] = v.clone();
                }
            }
            _ => {
                let positions = 1 + m.below(2).min(args.len() - 1);
                for _ in 0..positions {
                    let i = m.below(args.len());
                    out[i] = mutate_value(&out[i], m);
                }
            }
        }
        if out != args {
            return Some(out);
        }
    }
    None
}

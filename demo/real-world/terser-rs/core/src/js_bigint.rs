//! A small arbitrary-precision integer with the semantics of a JavaScript `BigInt` (`Terser` only
//! needs literals, `+ - * / % & | ^ << >> ~ unary -`, comparisons and `toString()`).
use std::cmp::Ordering;

/// Sign and magnitude (little-endian base 2^32 limbs, no leading zero limbs; zero is `neg == false`
/// and no limbs).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

fn trim(v: &mut Vec<u32>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    Ordering::Equal
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (a, b) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(a.len() + 1);
    let mut carry = 0u64;
    for (i, &x) in a.iter().enumerate() {
        let s = x as u64 + b.get(i).copied().unwrap_or(0) as u64 + carry;
        out.push(s as u32);
        carry = s >> 32;
    }
    if carry > 0 {
        out.push(carry as u32);
    }
    out
}

/// `a - b` where `a >= b`.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, &x) in a.iter().enumerate() {
        let mut d = x as i64 - b.get(i).copied().unwrap_or(0) as i64 - borrow;
        if d < 0 {
            d += 1 << 32;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(d as u32);
    }
    trim(&mut out);
    out
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = out[i + j] as u64 + x as u64 * y as u64 + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        let mut k = i + b.len();
        while carry > 0 {
            let t = out[k] as u64 + carry;
            out[k] = t as u32;
            carry = t >> 32;
            k += 1;
        }
    }
    trim(&mut out);
    out
}

fn shl_mag(a: &[u32], n: usize) -> Vec<u32> {
    if a.is_empty() {
        return Vec::new();
    }
    let limbs = n / 32;
    let bits = n % 32;
    let mut out = vec![0u32; limbs];
    if bits == 0 {
        out.extend_from_slice(a);
    } else {
        let mut carry = 0u32;
        for &x in a {
            out.push((x << bits) | carry);
            carry = x >> (32 - bits);
        }
        if carry > 0 {
            out.push(carry);
        }
    }
    out
}

fn shr_mag(a: &[u32], n: usize) -> Vec<u32> {
    let limbs = n / 32;
    let bits = n % 32;
    if limbs >= a.len() {
        return Vec::new();
    }
    let src = &a[limbs..];
    let mut out = Vec::with_capacity(src.len());
    for i in 0..src.len() {
        let lo = src[i] >> bits;
        let hi = if bits > 0 && i + 1 < src.len() {
            src[i + 1] << (32 - bits)
        } else {
            0
        };
        out.push(lo | hi);
    }
    trim(&mut out);
    out
}

fn bit_len(a: &[u32]) -> usize {
    match a.last() {
        None => 0,
        Some(&top) => a.len() * 32 - top.leading_zeros() as usize,
    }
}

fn divrem_small(a: &[u32], d: u32) -> (Vec<u32>, u32) {
    let mut out = vec![0u32; a.len()];
    let mut rem = 0u64;
    for i in (0..a.len()).rev() {
        let cur = (rem << 32) | a[i] as u64;
        out[i] = (cur / d as u64) as u32;
        rem = cur % d as u64;
    }
    trim(&mut out);
    (out, rem as u32)
}

/// Magnitude division (shift and subtract).
fn divrem_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let (q, r) = divrem_small(a, b[0]);
        return (q, if r == 0 { Vec::new() } else { vec![r] });
    }
    let n = bit_len(a);
    let mut q = vec![0u32; a.len()];
    let mut r: Vec<u32> = Vec::new();
    for i in (0..n).rev() {
        r = shl_mag(&r, 1);
        if (a[i / 32] >> (i % 32)) & 1 == 1 {
            if r.is_empty() {
                r.push(1);
            } else {
                r[0] |= 1;
            }
        }
        if cmp_mag(&r, b) != Ordering::Less {
            r = sub_mag(&r, b);
            q[i / 32] |= 1 << (i % 32);
        }
    }
    trim(&mut q);
    (q, r)
}

impl BigInt {
    pub fn zero() -> BigInt {
        BigInt::default()
    }
    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }
    /// `self * 2^k`.
    pub fn shl_bits(&self, k: usize) -> BigInt {
        BigInt::new(self.neg, shl_mag(&self.mag, k))
    }
    /// `floor(self / 2^k)`.
    pub fn shr_bits(&self, k: usize) -> BigInt {
        self.shr_floor(k)
    }
    /// The magnitude modulo `2^k`, as a non-negative number.
    pub fn low_bits(&self, k: usize) -> BigInt {
        let mut m: Vec<u32> = self.mag.iter().take(k.div_ceil(32)).copied().collect();
        if !k.is_multiple_of(32)
            && let Some(last) = m.last_mut()
        {
            *last &= (1u32 << (k % 32)) - 1;
        }
        BigInt::new(false, m)
    }
    fn new(neg: bool, mut mag: Vec<u32>) -> BigInt {
        trim(&mut mag);
        BigInt {
            neg: neg && !mag.is_empty(),
            mag,
        }
    }
    pub fn from_i64(v: i64) -> BigInt {
        let m = v.unsigned_abs();
        BigInt::new(v < 0, vec![m as u32, (m >> 32) as u32])
    }
    /// `BigInt(string)` for a literal's text: decimal or `0x`/`0o`/`0b` prefixed. (`BigInt("")` is
    /// `0n`; surrounding whitespace is trimmed; a sign is allowed on decimal only.)
    pub fn parse(s: &str) -> Option<BigInt> {
        let s = s.trim_matches(crate::js_ops::is_js_whitespace);
        if s.is_empty() {
            return Some(BigInt::zero());
        }
        let (radix, digits, neg) = if let Some(r) = s.strip_prefix("0x").or(s.strip_prefix("0X")) {
            (16, r, false)
        } else if let Some(r) = s.strip_prefix("0o").or(s.strip_prefix("0O")) {
            (8, r, false)
        } else if let Some(r) = s.strip_prefix("0b").or(s.strip_prefix("0B")) {
            (2, r, false)
        } else if let Some(r) = s.strip_prefix('-') {
            (10, r, true)
        } else if let Some(r) = s.strip_prefix('+') {
            (10, r, false)
        } else {
            (10, s, false)
        };
        if digits.is_empty() {
            return None;
        }
        let mut mag: Vec<u32> = Vec::new();
        for c in digits.chars() {
            let d = c.to_digit(radix)?;
            // mag = mag * radix + d
            let mut carry = d as u64;
            for limb in mag.iter_mut() {
                let t = *limb as u64 * radix as u64 + carry;
                *limb = t as u32;
                carry = t >> 32;
            }
            if carry > 0 {
                mag.push(carry as u32);
            }
        }
        Some(BigInt::new(neg, mag))
    }
    /// `x.toString()`.
    pub fn to_decimal(&self) -> String {
        if self.mag.is_empty() {
            return "0".into();
        }
        let mut parts: Vec<u32> = Vec::new();
        let mut cur = self.mag.clone();
        while !cur.is_empty() {
            let (q, r) = divrem_small(&cur, 1_000_000_000);
            parts.push(r);
            cur = q;
        }
        let mut s = String::new();
        if self.neg {
            s.push('-');
        }
        s.push_str(&parts.last().map(|p| p.to_string()).unwrap_or_default());
        for p in parts.iter().rev().skip(1) {
            s.push_str(&format!("{p:09}"));
        }
        s
    }
    /// `Number(x)`, rounding to nearest even.
    pub fn to_f64(&self) -> f64 {
        if self.mag.is_empty() {
            return 0.0;
        }
        let bl = bit_len(&self.mag);
        let v = if bl <= 64 {
            let mut m = 0u64;
            for (i, l) in self.mag.iter().enumerate() {
                m |= (*l as u64) << (32 * i);
            }
            m as f64
        } else if bl > 1024 {
            f64::INFINITY
        } else {
            // keep the top 64 bits and a sticky bit, then scale
            let shift = bl - 64;
            let top = shr_mag(&self.mag, shift);
            let mut m = 0u64;
            for (i, l) in top.iter().enumerate() {
                m |= (*l as u64) << (32 * i);
            }
            let sticky = {
                let back = shl_mag(&top, shift);
                cmp_mag(&back, &self.mag) != Ordering::Equal
            };
            if sticky {
                m |= 1;
            }
            (m as f64) * 2f64.powi(shift as i32)
        };
        if self.neg { -v } else { v }
    }
    pub fn neg(&self) -> BigInt {
        BigInt::new(!self.neg, self.mag.clone())
    }
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg {
            return BigInt::new(self.neg, add_mag(&self.mag, &o.mag));
        }
        match cmp_mag(&self.mag, &o.mag) {
            Ordering::Equal => BigInt::zero(),
            Ordering::Greater => BigInt::new(self.neg, sub_mag(&self.mag, &o.mag)),
            Ordering::Less => BigInt::new(o.neg, sub_mag(&o.mag, &self.mag)),
        }
    }
    pub fn sub(&self, o: &BigInt) -> BigInt {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &BigInt) -> BigInt {
        BigInt::new(self.neg != o.neg, mul_mag(&self.mag, &o.mag))
    }
    /// Truncating division and remainder (`/`, `%`); `None` for a zero divisor.
    pub fn divrem(&self, o: &BigInt) -> Option<(BigInt, BigInt)> {
        if o.is_zero() {
            return None;
        }
        let (q, r) = divrem_mag(&self.mag, &o.mag);
        Some((BigInt::new(self.neg != o.neg, q), BigInt::new(self.neg, r)))
    }
    /// Compares with a number exactly, as `BigInt < Number` does in the language (`None` for `NaN`).
    pub fn compare_f64(&self, n: f64) -> Option<Ordering> {
        if n.is_nan() {
            return None;
        }
        if n.is_infinite() {
            return Some(if n > 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        }
        let t = n.trunc();
        let whole = if t == 0.0 {
            BigInt::zero()
        } else {
            BigInt::parse(&format!("{t:.0}")).unwrap_or_default()
        };
        Some(match self.compare(&whole) {
            Ordering::Equal => {
                let frac = n - t;
                if frac > 0.0 {
                    Ordering::Less
                } else if frac < 0.0 {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            }
            o => o,
        })
    }
    pub fn compare(&self, o: &BigInt) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &o.mag),
            (true, true) => cmp_mag(&o.mag, &self.mag),
        }
    }
    /// Two's complement limbs, `n` limbs long.
    fn twos(&self, n: usize) -> Vec<u32> {
        let mut v = self.mag.clone();
        v.resize(n, 0);
        if self.neg {
            for l in v.iter_mut() {
                *l = !*l;
            }
            let mut i = 0;
            loop {
                if i == n {
                    break;
                }
                let (s, c) = v[i].overflowing_add(1);
                v[i] = s;
                if !c {
                    break;
                }
                i += 1;
            }
        }
        v
    }
    fn from_twos(mut v: Vec<u32>) -> BigInt {
        let neg = v.last().is_some_and(|l| l >> 31 == 1);
        if neg {
            for l in v.iter_mut() {
                *l = !*l;
            }
            let n = v.len();
            let mut i = 0;
            while i < n {
                let (s, c) = v[i].overflowing_add(1);
                v[i] = s;
                if !c {
                    break;
                }
                i += 1;
            }
        }
        BigInt::new(neg, v)
    }
    fn bitop(&self, o: &BigInt, f: impl Fn(u32, u32) -> u32) -> BigInt {
        let n = self.mag.len().max(o.mag.len()) + 1;
        let a = self.twos(n);
        let b = o.twos(n);
        BigInt::from_twos(a.iter().zip(b.iter()).map(|(x, y)| f(*x, *y)).collect())
    }
    pub fn and(&self, o: &BigInt) -> BigInt {
        self.bitop(o, |a, b| a & b)
    }
    pub fn or(&self, o: &BigInt) -> BigInt {
        self.bitop(o, |a, b| a | b)
    }
    pub fn xor(&self, o: &BigInt) -> BigInt {
        self.bitop(o, |a, b| a ^ b)
    }
    /// `~x` is `-x - 1`.
    pub fn not(&self) -> BigInt {
        self.neg().sub(&BigInt::from_i64(1))
    }
    /// `x << n` (n may be negative: a right shift). `None` when the result would be unreasonably big.
    pub fn shl(&self, n: &BigInt) -> Option<BigInt> {
        if self.is_zero() {
            return Some(BigInt::zero());
        }
        if n.mag.len() > 1 {
            // beyond 2^32 bits
            return if n.neg {
                Some(if self.neg {
                    BigInt::from_i64(-1)
                } else {
                    BigInt::zero()
                })
            } else {
                None
            };
        }
        let k = n.mag.first().copied().unwrap_or(0) as usize;
        if !n.neg {
            if k > (1 << 24) {
                return None;
            }
            Some(BigInt::new(self.neg, shl_mag(&self.mag, k)))
        } else {
            Some(self.shr_floor(k))
        }
    }
    /// `x >> n` for a non-negative count, rounding toward negative infinity.
    fn shr_floor(&self, k: usize) -> BigInt {
        let q = shr_mag(&self.mag, k);
        if !self.neg {
            return BigInt::new(false, q);
        }
        // a negative value rounds away from zero when bits were lost
        let back = shl_mag(&q, k);
        let lost = cmp_mag(&back, &self.mag) != Ordering::Equal;
        let mut r = BigInt::new(true, q);
        if lost {
            r = r.sub(&BigInt::from_i64(1));
        }
        r
    }
    pub fn shr(&self, n: &BigInt) -> Option<BigInt> {
        self.shl(&n.neg())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &str) -> BigInt {
        BigInt::parse(s).unwrap()
    }

    #[test]
    fn arithmetic() {
        assert_eq!(
            b("123456789012345678901234567890").to_decimal(),
            "123456789012345678901234567890"
        );
        assert_eq!(b("0x10").to_decimal(), "16");
        assert_eq!(b("0b11").add(&b("0o7")).to_decimal(), "10");
        assert_eq!(b("-5").mul(&b("7")).to_decimal(), "-35");
        assert_eq!(
            b("100000000000000000000").sub(&b("1")).to_decimal(),
            "99999999999999999999"
        );
        let (q, r) = b("-7").divrem(&b("2")).unwrap();
        assert_eq!((q.to_decimal(), r.to_decimal()), ("-3".into(), "-1".into()));
        let (q, r) = b("340282366920938463463374607431768211456")
            .divrem(&b("18446744073709551617"))
            .unwrap();
        assert_eq!(q.to_decimal(), "18446744073709551615");
        assert_eq!(r.to_decimal(), "1");
        assert_eq!(b("-5").and(&b("3")).to_decimal(), "3");
        assert_eq!(b("-5").or(&b("3")).to_decimal(), "-5");
        assert_eq!(b("-5").xor(&b("3")).to_decimal(), "-8");
        assert_eq!(b("5").not().to_decimal(), "-6");
        assert_eq!(b("-5").shr(&b("1")).unwrap().to_decimal(), "-3");
        assert_eq!(b("-4").shr(&b("1")).unwrap().to_decimal(), "-2");
        assert_eq!(
            b("1").shl(&b("70")).unwrap().to_decimal(),
            "1180591620717411303424"
        );
        assert_eq!(b("5").shl(&b("-1")).unwrap().to_decimal(), "2");
    }

    #[test]
    fn strings_read_as_bigints_with_javascript_whitespace() {
        let p = |t: &str| BigInt::parse(t).map(|b| b.to_decimal());
        assert_eq!(p(" 12 \u{2028}"), Some("12".to_string()));
        assert_eq!(p("\u{feff}+5"), Some("5".to_string()));
        assert_eq!(p("-0"), Some("0".to_string()));
        assert_eq!(p("0b101"), Some("5".to_string()));
        assert_eq!(p("0O17"), Some("15".to_string()));
        assert_eq!(p("0XFf"), Some("255".to_string()));
        assert_eq!(p(""), Some("0".to_string()));
        // U+0085 is not white space in JavaScript, U+180E neither
        assert_eq!(p("\u{85}1"), None);
        assert_eq!(p("\u{180e}1"), None);
        assert_eq!(p("-0x1"), None);
        assert_eq!(p("0x"), None);
        assert_eq!(p("1e3"), None);
        assert_eq!(p("1n"), None);
    }

    #[test]
    fn a_huge_bigint_is_infinity_as_a_number() {
        let big = BigInt::parse("1").unwrap().shl_bits(2000);
        assert_eq!(big.to_f64(), f64::INFINITY);
        assert_eq!(big.neg().to_f64(), f64::NEG_INFINITY);
        let max = BigInt::parse("1")
            .unwrap()
            .shl_bits(1024)
            .sub(&BigInt::parse("1").unwrap());
        assert_eq!(max.to_f64(), f64::INFINITY);
        // half-way between the largest double and 2^1024 rounds to even: infinity
        let one = BigInt::parse("1").unwrap();
        let half_way = one.shl_bits(1024).sub(&one.shl_bits(970));
        assert_eq!(half_way.to_f64(), f64::INFINITY);
        let below = one.shl_bits(1024).sub(&one.shl_bits(971));
        assert_eq!(below.to_f64(), f64::MAX);
    }
}

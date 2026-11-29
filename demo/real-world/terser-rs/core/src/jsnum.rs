//! JavaScript number-to-string conversions: `Number.prototype.toString()` and
//! `Number.prototype.toString(16)` as V8 implements them.
//!
//! (`core/src/js.rs` has no `number_to_string` yet; when it grows one, this module can go away.)

/// JS `Number.prototype.toString()`: `1e+21`, `5e-324`, `0` for `-0`, `NaN`, `Infinity`, and the
/// shortest digits that read back as the same number (the closest of them on a tie, as V8 picks).
/// The digits come from serde_json's printer, as in `utils-rs/src/js.rs`.
pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.fract() == 0.0 && x.abs() < 9007199254740992.0 {
        return (x as i64).to_string();
    }
    let json = serde_json::to_string(&x).unwrap_or_default();
    let (sign, json) = match json.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", json.as_str()),
    };
    let (mantissa, exponent) = match json.find(['e', 'E']) {
        Some(i) => (&json[..i], json[i + 1..].parse::<i64>().unwrap_or(0)),
        None => (json, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let lead = all.len() - all.trim_start_matches('0').len();
    let digits = all[lead..].trim_end_matches('0');
    let k = digits.len() as i64;
    let n = int.len() as i64 - lead as i64 + exponent;
    let mut out = String::with_capacity(digits.len() + 8);
    out.push_str(sign);
    if k <= n && n <= 21 {
        out.push_str(digits);
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(digits);
    } else {
        let e = n - 1;
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        out.push_str(&e.abs().to_string());
    }
    out
}

/// `x.toString(16)` for a number whose fractional part is zero (all the code generator asks for).
/// V8 prints the exact digits of the integer value. `NaN` and the infinities print as `toString()`
/// does; for a number with a fraction this returns the integer part only.
pub fn integer_to_hex_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    let value = x.abs().floor();
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i64;
    let mantissa = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    // value = mantissa * 2^(biased - 1075); below 2^53 the value fits an integer exactly.
    let shift = biased - 1075;
    let mut out = String::new();
    if x < 0.0 {
        out.push('-');
    }
    if shift <= 0 {
        out.push_str(&format!("{:x}", (value as u64)));
    } else {
        out.push_str(&format!("{:x}", mantissa << (shift % 4)));
        out.extend(std::iter::repeat_n('0', (shift / 4) as usize));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_numbers_as_js_does() {
        for (x, js) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-1.5, "-1.5"),
            (0.1, "0.1"),
            (1e21, "1e+21"),
            (1e-7, "1e-7"),
            (123456789012345680000.0, "123456789012345680000"),
            (0.000001, "0.000001"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (4.35, "4.35"),
            (9007199254740993.0, "9007199254740992"),
            // 987515062553582.25 and its like: two shortest candidates with the exact value in the middle; V8 takes the
            // lower one, the digit generator Rust prints with the upper one (written as bits: clippy would round the literal)
            (f64::from_bits(0x430c111e241c5f72), "987515062553582.2"),
            (f64::from_bits(0x43072a867fd03412), "815085202835074.2"),
            (f64::from_bits(0x4304ff0e783ca28a), "738742143259729.2"),
            (123456789.125, "123456789.125"),
            (2.5e-7, "2.5e-7"),
        ] {
            assert_eq!(number_to_string(x), js, "{x:e}");
        }
    }

    #[test]
    fn radix_digits() {
        assert_eq!(integer_to_hex_string(255.0), "ff");
        assert_eq!(integer_to_hex_string(1e21), "3635c9adc5dea00000");
        assert_eq!(integer_to_hex_string(9007199254740994.0), "20000000000002");
        assert_eq!(integer_to_hex_string(-16.0), "-10");
        assert_eq!(integer_to_hex_string(f64::INFINITY), "Infinity");
        assert_eq!(integer_to_hex_string(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(integer_to_hex_string(f64::NAN), "NaN");
        assert_eq!(integer_to_hex_string(-0.0), "0");
    }
}

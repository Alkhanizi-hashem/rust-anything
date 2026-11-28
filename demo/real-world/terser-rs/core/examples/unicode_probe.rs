//! Prints, for every code point (lone surrogates as single units), one hex digit: bit 0 is_identifier_start,
//! bit 1 is_identifier_char, bit 2 is_identifier_start_broad, bit 3 is_identifier_char_broad; then the
//! same for is_identifier_string("a" + ch + "a") and ("" + ch). Compared with lib/unicode.js by
//! scripts/compare-unicode.mjs.
use terser_core::js;
use terser_core::unicode::*;
fn main() {
    let mut out = String::new();
    for cp in 0u32..=0x10FFFF {
        let s: String = if (0xD800..0xE000).contains(&cp) {
            js::from_units(&[cp as u16])
        } else {
            char::from_u32(cp).map(String::from).unwrap_or_default()
        };
        let mut d = 0;
        if is_identifier_start(&s) {
            d |= 1;
        }
        if is_identifier_char(&s) {
            d |= 2;
        }
        if is_identifier_start_broad(&s) {
            d |= 4;
        }
        if is_identifier_char_broad(&s) {
            d |= 8;
        }
        out.push(char::from_digit(d, 16).unwrap_or('0'));
        let mut e = 0;
        if is_identifier_string(&s, false) {
            e |= 1;
        }
        if is_identifier_string(&s, true) {
            e |= 2;
        }
        let w = format!("a{s}a");
        if is_identifier_string(&w, false) {
            e |= 4;
        }
        if is_identifier_string(&w, true) {
            e |= 8;
        }
        out.push(char::from_digit(e, 16).unwrap_or('0'));
        let _ = get_full_char(&s, 0);
    }
    println!("{out}");
}

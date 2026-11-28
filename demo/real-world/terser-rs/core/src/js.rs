//! JavaScript string semantics on Rust strings.
//!
//! Terser works on JS strings, which are UTF-16 and may hold lone surrogates (`"\ud800"`).
//! A Rust `str` cannot, so a lone surrogate unit `u` is stored as the private-use character
//! U+10D800 + (u - 0xD800), and [`length`], [`char_code_at`] and [`encode`] map it back. A source
//! that contains those private-use characters itself would be misread; none does in practice.

const LONE_BASE: u32 = 0x10D800;

/// The UTF-16 units of `s`, lone surrogates restored.
pub fn units(s: &str) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let cp = c as u32;
        if (LONE_BASE..LONE_BASE + 0x800).contains(&cp) {
            out.push((cp - LONE_BASE + 0xD800) as u16);
        } else {
            let mut buf = [0u16; 2];
            out.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
    out
}

/// A Rust string from UTF-16 units, lone surrogates mapped to their private-use stand-ins.
pub fn from_units(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        if (0xD800..0xDC00).contains(&u)
            && i + 1 < units.len()
            && (0xDC00..0xE000).contains(&units[i + 1])
        {
            let cp = 0x10000 + (((u as u32) - 0xD800) << 10) + ((units[i + 1] as u32) - 0xDC00);
            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            i += 2;
        } else if (0xD800..0xE000).contains(&u) {
            out.push(char::from_u32(LONE_BASE + (u as u32 - 0xD800)).unwrap_or('\u{fffd}'));
            i += 1;
        } else {
            out.push(char::from_u32(u as u32).unwrap_or('\u{fffd}'));
            i += 1;
        }
    }
    out
}

/// `s.length`.
pub fn length(s: &str) -> usize {
    s.chars()
        .map(|c| {
            let cp = c as u32;
            if (LONE_BASE..LONE_BASE + 0x800).contains(&cp) || cp < 0x10000 {
                1
            } else {
                2
            }
        })
        .sum()
}

/// `s.charCodeAt(i)`; `None` is NaN.
pub fn char_code_at(s: &str, i: usize) -> Option<u16> {
    units(s).get(i).copied()
}

/// The string to write to a file or stdout: lone surrogates become U+FFFD, as Node does.
pub fn encode(s: &str) -> String {
    s.chars()
        .map(|c| {
            let cp = c as u32;
            if (LONE_BASE..LONE_BASE + 0x800).contains(&cp) {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

/// `s.substr(start, len)` / `s.slice` on UTF-16 offsets.
pub fn slice(s: &str, start: usize, end: usize) -> String {
    let u = units(s);
    let end = end.min(u.len());
    let start = start.min(end);
    from_units(&u[start..end])
}

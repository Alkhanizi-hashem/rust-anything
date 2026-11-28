//! The Rust port of `net.starlark.java.spelling.SpellChecker`: the spelling suggestions of
//! Starlark's error messages ("did you mean 'x'?").
//!
//! Java strings are UTF-16: `length()` counts code units and `charAt` returns one, so the edit
//! distance runs over code units, not Rust `char`s.

#![forbid(unsafe_code)]

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Port of `editDistance` (`src/main/java/net/starlark/java/spelling/SpellChecker.java:33`).
///
/// The Levenshtein distance, or -1 when it would exceed `max_edit_distance`.
pub fn edit_distance(s1: String, s2: String, max_edit_distance: i64) -> Result<i64, String> {
    if s1 == s2 {
        return Ok(0);
    }
    let (a, b) = (units(&s1), units(&s2));
    if (a.len() as i64 - b.len() as i64).abs() > max_edit_distance {
        return Ok(-1);
    }
    // One row of the matrix: `row[j - 1]` is the left cell, `row[j]` the top one, and `previous`
    // the top-left one.
    let mut row: Vec<i64> = (0..=b.len() as i64).collect();
    for i in 1..=a.len() {
        row[0] = i as i64;
        let mut best_in_the_row = row[0];
        let mut previous = i as i64 - 1;
        for j in 1..=b.len() {
            let old = row[j];
            row[j] = (previous + i64::from(a[i - 1] != b[j - 1])).min(1 + row[j - 1].min(row[j]));
            previous = old;
            best_in_the_row = best_in_the_row.min(row[j]);
        }
        if best_in_the_row > max_edit_distance {
            return Ok(-1);
        }
    }
    let result = row[b.len()];
    Ok(if result <= max_edit_distance {
        result
    } else {
        -1
    })
}

/// Port of `suggest` (`src/main/java/net/starlark/java/spelling/SpellChecker.java:82`).
///
/// The word most similar to `input`, ignoring case, or `None`; the first of equals wins.
pub fn suggest(input: String, words: Vec<String>) -> Result<Option<String>, String> {
    let mut best = None;
    // The expected number of typos depends on the length of the word, in UTF-16 units.
    let mut best_distance = 5.min((units(&input).len() as i64 + 1) / 2);
    let input = input.to_lowercase();
    for candidate in words {
        let d = edit_distance(input.clone(), candidate.to_lowercase(), best_distance)?;
        if d >= 0 && d < best_distance {
            best_distance = d;
            best = Some(candidate);
        }
    }
    Ok(best)
}

/// Port of `didYouMean` (`src/main/java/net/starlark/java/spelling/SpellChecker.java:102`).
pub fn did_you_mean(input: String, words: Vec<String>) -> Result<String, String> {
    Ok(match suggest(input, words)? {
        None => String::new(),
        Some(suggestion) => format!(" (did you mean '{suggestion}'?)"),
    })
}

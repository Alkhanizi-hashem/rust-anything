//! `lib/sourcemap.js` and the parts of `@jridgewell/source-map` it uses: a generator that records
//! mappings (with the same skipping of segments that add no information) and writes them as a
//! version 3 map with VLQ-encoded `mappings`.
//!
//! Lines are 1-based and columns 0-based in `add`, as in Terser.
use crate::jsvalue::{JsValue, Obj};
use std::collections::HashMap;

/// One segment of a generated line: `src` is `Some((source, line, column, name))` for a mapped
/// one, `None` for a segment that maps nothing.
#[derive(Clone, PartialEq, Debug)]
struct Seg {
    col: i64,
    src: Option<(usize, i64, i64, Option<usize>)>,
}

/// `SetArray`: strings in insertion order with their index. `None` is `undefined`, which a source
/// can be and which is written as `null`.
#[derive(Default, Debug)]
struct StrSet {
    array: Vec<Option<String>>,
    index: HashMap<Option<String>, usize>,
}

impl StrSet {
    fn put(&mut self, key: Option<&str>) -> usize {
        let key = key.map(str::to_string);
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        self.array.push(key.clone());
        let i = self.array.len() - 1;
        self.index.insert(key, i);
        i
    }
}

fn json_strings(set: &StrSet) -> JsValue {
    JsValue::arr(
        set.array
            .iter()
            .map(|n| n.as_deref().map_or(JsValue::Null, JsValue::str))
            .collect(),
    )
}

/// `SourceMapGenerator` (`@jridgewell/source-map`, which wraps `GenMapping`).
#[derive(Default, Debug)]
pub struct Generator {
    names: StrSet,
    sources: StrSet,
    sources_content: Vec<Option<String>>,
    mappings: Vec<Vec<Seg>>,
    /// `file` and `sourceRoot` as given (a truthy value of any type is written as it is)
    file: JsValue,
    root: JsValue,
}

impl Generator {
    pub fn new(file: JsValue, root: JsValue) -> Generator {
        Generator {
            file,
            root,
            ..Generator::default()
        }
    }

    /// `maybeAddMapping`: a segment is dropped when it adds nothing to the one before it.
    /// `generated` is `(line, column)`, `original` `(line, column)` and `source` `None` for a
    /// mapping that maps nothing.
    pub fn add_mapping(
        &mut self,
        generated: (i64, i64),
        source: Option<&str>,
        original: (i64, i64),
        name: Option<&str>,
    ) {
        let gen_line = (generated.0 - 1).max(0) as usize;
        let gen_col = generated.1;
        while self.mappings.len() <= gen_line {
            self.mappings.push(Vec::new());
        }
        let line = &mut self.mappings[gen_line];
        // `getColumnIndex`: the place after the last segment whose column is not greater
        let mut index = line.len();
        let mut i = line.len() as i64 - 1;
        while i >= 0 {
            if gen_col >= line[i as usize].col {
                break;
            }
            index = i as usize;
            i -= 1;
        }
        let source = source.filter(|s| !s.is_empty());
        let Some(source) = source else {
            // `skipSourceless`
            if index == 0 || line[index - 1].src.is_none() {
                return;
            }
            line.insert(
                index,
                Seg {
                    col: gen_col,
                    src: None,
                },
            );
            return;
        };
        let sources_index = self.sources.put(Some(source));
        let names_index = name
            .filter(|n| !n.is_empty())
            .map(|n| self.names.put(Some(n)));
        if sources_index == self.sources_content.len() {
            self.sources_content.push(None);
        }
        let new = Seg {
            col: gen_col,
            src: Some((sources_index, original.0 - 1, original.1, names_index)),
        };
        // `skipSource`
        if index > 0 {
            let prev = &line[index - 1];
            if let (Some(p), Some(n)) = (&prev.src, &new.src)
                && p == n
            {
                return;
            }
        }
        line.insert(index, new);
    }

    /// `setSourceContent`: also adds the source when it is new.
    pub fn set_source_content(&mut self, source: Option<&str>, content: Option<&str>) {
        let i = self.sources.put(source);
        while self.sources_content.len() <= i {
            self.sources_content.push(None);
        }
        self.sources_content[i] = content.map(str::to_string);
    }

    /// The `mappings` string: `encode(decoded)`.
    fn encode(&self) -> String {
        // `removeEmptyFinalLines`
        let mut len = self.mappings.len();
        while len > 0 && self.mappings[len - 1].is_empty() {
            len -= 1;
        }
        let mut out = String::new();
        let mut state = [0i64; 5];
        for (i, line) in self.mappings[..len].iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            if line.is_empty() {
                continue;
            }
            state[0] = 0;
            for (j, seg) in line.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                encode_integer(&mut out, &mut state, 0, seg.col);
                if let Some((s, l, c, n)) = seg.src {
                    encode_integer(&mut out, &mut state, 1, s as i64);
                    encode_integer(&mut out, &mut state, 2, l);
                    encode_integer(&mut out, &mut state, 3, c);
                    if let Some(n) = n {
                        encode_integer(&mut out, &mut state, 4, n as i64);
                    }
                }
            }
        }
        out
    }

    /// `getEncoded()` after `clean`: the map as a JavaScript object, in Terser's key order.
    pub fn to_object(&self) -> JsValue {
        let mut o = Obj::new();
        o.define("version", JsValue::Num(3.0));
        if self.file.truthy() {
            o.define("file", self.file.clone());
        }
        o.define("names", json_strings(&self.names));
        if self.root.truthy() {
            o.define("sourceRoot", self.root.clone());
        }
        o.define("sources", json_strings(&self.sources));
        // `sourcesContent` is dropped when every entry is null or undefined
        let mut content: Vec<Option<&String>> =
            self.sources_content.iter().map(|c| c.as_ref()).collect();
        content.resize(self.sources.array.len().max(content.len()), None);
        if content.iter().any(|c| c.is_some()) {
            o.define(
                "sourcesContent",
                JsValue::arr(
                    content
                        .iter()
                        .map(|c| c.map_or(JsValue::Null, |s| JsValue::str(s)))
                        .collect(),
                ),
            );
        }
        o.define("mappings", JsValue::str(&self.encode()));
        JsValue::obj(o)
    }
}

/// `SourceMap(options)` of `lib/sourcemap.js`, without an input map: what the printer adds to.
#[derive(Debug)]
pub struct SourceMap {
    gen_: Generator,
    /// `sourcesContent`: the text of each input file by name, then the input map's own
    contents: HashMap<String, String>,
    /// `orig_map`, when `sourceMap.content` is given
    orig: Option<Consumer>,
    /// the first exception `originalPositionFor` would have thrown
    pub error: Option<String>,
}

impl SourceMap {
    pub fn new(file: JsValue, root: JsValue, contents: HashMap<String, String>) -> SourceMap {
        SourceMap {
            gen_: Generator::new(file, root),
            contents,
            orig: None,
            error: None,
        }
    }

    /// `options.orig`: later mappings go through the input map. With `include_sources`, its
    /// `sourcesContent` replaces the text of a file of the same (resolved) name.
    pub fn with_orig(mut self, orig: Consumer, include_sources: bool) -> SourceMap {
        if include_sources {
            for (name, content) in orig.sources.iter().zip(&orig.sources_content) {
                if let Some(text) = content.as_ref().filter(|t| !t.is_empty()) {
                    self.contents.insert(name.clone(), text.clone());
                }
            }
        }
        self.orig = Some(orig);
        self
    }

    /// `add(source, gen_line, gen_col, orig_line, orig_col, name)`.
    pub fn add(
        &mut self,
        source: Option<&str>,
        gen_line: i64,
        gen_col: i64,
        orig_line: i64,
        orig_col: i64,
        name: Option<&str>,
    ) {
        let mut source = source.map(str::to_string);
        let (mut orig_line, mut orig_col) = (orig_line, orig_col);
        let mut name = name.map(str::to_string);
        if let Some(orig) = &self.orig {
            match orig.original_position_for(orig_line, orig_col) {
                Err(message) => {
                    self.error.get_or_insert(message);
                    return;
                }
                Ok(None) => {
                    // `info.source === null`: a mapping that maps nothing, and no source content
                    self.gen_
                        .add_mapping((gen_line, gen_col), None, (0, 0), None);
                    return;
                }
                Ok(Some(info)) => {
                    // an index outside `sources` reads `undefined`
                    source = usize::try_from(info.source)
                        .ok()
                        .and_then(|i| orig.sources.get(i).cloned());
                    orig_line = info.line;
                    orig_col = info.column;
                    name = info.name.filter(|n| !n.is_empty()).or(name);
                }
            }
        }
        self.gen_.add_mapping(
            (gen_line, gen_col),
            source.as_deref(),
            (orig_line, orig_col),
            name.as_deref(),
        );
        // `generator.setSourceContent(source, sourcesContent[source])`; an undefined source is the
        // string "undefined" as a key
        let content = self
            .contents
            .get(source.as_deref().unwrap_or("undefined"))
            .cloned();
        self.gen_
            .set_source_content(source.as_deref(), content.as_deref());
    }

    /// `getEncoded()`.
    pub fn get_encoded(&self) -> JsValue {
        self.gen_.to_object()
    }
}

/// What `originalPositionFor` found: the source as an index into `sources` (which can be out of
/// range, as in a hand-made map), the 1-based line, the column and the name.
pub struct Original {
    pub source: i64,
    pub line: i64,
    pub column: i64,
    pub name: Option<String>,
}

/// `[column]` or `[column, source, line, column, name?]`.
#[derive(Clone, Copy, Debug)]
struct Decoded {
    col: i32,
    src: Option<(i32, i32, i32, Option<i32>)>,
}

/// `new SourceMapConsumer(map)` (`@jridgewell/trace-mapping`'s `TraceMap` over a string of
/// `mappings`).
#[derive(Debug)]
pub struct Consumer {
    /// `resolvedSources`
    pub sources: Vec<String>,
    /// `sourcesContent[i]`, `None` when null, missing or empty
    pub sources_content: Vec<Option<String>>,
    names: Vec<String>,
    lines: Vec<Vec<Decoded>>,
}

impl Consumer {
    /// `map` is the parsed JSON. A map this port does not read (`sections`, `mappings` that are not a
    /// string, sources or names that are not strings) is an `Err` with the reason.
    pub fn new(map: &JsValue) -> Result<Consumer, String> {
        let text = |v: JsValue| -> Result<Option<String>, String> {
            match v {
                JsValue::Undef | JsValue::Null => Ok(None),
                JsValue::Str(s) => Ok(Some(s.to_string())),
                _ => Err(
                    "a source map with a source, name or sourcesContent that is not a string"
                        .into(),
                ),
            }
        };
        let list = |v: JsValue| -> Result<Vec<JsValue>, String> {
            match v {
                JsValue::Arr(a) => Ok(a.borrow().clone()),
                JsValue::Undef | JsValue::Null => Ok(Vec::new()),
                _ => {
                    Err("a source map whose sources, names or sourcesContent are not arrays".into())
                }
            }
        };
        let err = |e: crate::jsvalue::Thrown| e.message;
        let source_root = match map.get_prop("sourceRoot").map_err(err)? {
            JsValue::Str(s) => s.to_string(),
            _ => String::new(),
        };
        let mappings = match map.get_prop("mappings").map_err(err)? {
            JsValue::Str(s) => s.to_string(),
            _ => return Err("a source map whose mappings are not a string".into()),
        };
        let from = if source_root.is_empty() {
            None
        } else {
            Some(resolve(&source_root, ""))
        };
        let mut sources = Vec::new();
        for s in list(map.get_prop("sources").map_err(err)?)? {
            let s = text(s)?.unwrap_or_default();
            sources.push(match &from {
                Some(from) => resolve(&s, from),
                None => s,
            });
        }
        let mut names = Vec::new();
        for n in list(map.get_prop("names").map_err(err)?)? {
            names.push(text(n)?.unwrap_or_default());
        }
        let mut sources_content = Vec::new();
        for c in list(map.get_prop("sourcesContent").map_err(err)?)? {
            sources_content.push(text(c)?.filter(|t| !t.is_empty()));
        }
        Ok(Consumer {
            sources,
            sources_content,
            names,
            lines: decode(&mappings),
        })
    }

    /// `originalPositionFor({line, column})` with the default bias (greatest lower bound).
    /// `Ok(None)` is the all-null answer; `Err` is the exception for a position that cannot exist.
    pub fn original_position_for(
        &self,
        line: i64,
        column: i64,
    ) -> Result<Option<Original>, String> {
        if line < 1 {
            return Err("`line` must be greater than 0 (lines start at line 1)".into());
        }
        if column < 0 {
            return Err(
                "`column` must be greater than or equal to 0 (columns start at column 0)".into(),
            );
        }
        let Some(segments) = self.lines.get((line - 1) as usize) else {
            return Ok(None);
        };
        // the last segment whose column is not greater; among equal columns, the first of them
        let upto = segments.partition_point(|s| i64::from(s.col) <= column);
        if upto == 0 {
            return Ok(None);
        }
        let mut index = upto - 1;
        let col = segments[index].col;
        if i64::from(col) == column {
            while index > 0 && segments[index - 1].col == col {
                index -= 1;
            }
        }
        let Some((source, line, column, name)) = segments[index].src else {
            return Ok(None);
        };
        Ok(Some(Original {
            source: i64::from(source),
            line: i64::from(line) + 1,
            column: i64::from(column),
            name: name
                .and_then(|n| usize::try_from(n).ok())
                .and_then(|n| self.names.get(n).cloned()),
        }))
    }
}

/// `decode` of `@jridgewell/sourcemap-codec`: 32-bit state that carries over from line to line
/// (only the column starts again), and a line whose columns go backwards is sorted.
fn decode(mappings: &str) -> Vec<Vec<Decoded>> {
    let bytes: Vec<u16> = mappings.encode_utf16().collect();
    let digit = |c: Option<&u16>| -> i32 {
        match c {
            Some(&c) if c < 128 => CHARS
                .iter()
                .position(|&x| u16::from(x) == c)
                .map_or(0, |p| p as i32),
            _ => 0,
        }
    };
    let mut state = [0i32; 5];
    let mut decoded = Vec::new();
    let mut line: Vec<Decoded> = Vec::new();
    let mut sorted = true;
    let mut last_col = 0;
    let mut i = 0;
    let integer = |i: &mut usize, state: &mut [i32; 5], j: usize| {
        let mut value = 0i32;
        let mut shift = 0u32;
        loop {
            let d = digit(bytes.get(*i));
            *i += 1;
            value |= (d & 31).wrapping_shl(shift);
            shift += 5;
            if d & 32 == 0 {
                break;
            }
        }
        let negate = value & 1 != 0;
        value = ((value as u32) >> 1) as i32;
        if negate {
            value = i32::MIN | value.wrapping_neg();
        }
        state[j] = state[j].wrapping_add(value);
    };
    let more =
        |i: usize| i < bytes.len() && bytes[i] != u16::from(b',') && bytes[i] != u16::from(b';');
    while i < bytes.len() {
        let c = bytes[i];
        if c == u16::from(b',') {
            i += 1;
        } else if c == u16::from(b';') {
            state[0] = 0;
            last_col = 0;
            if !sorted {
                line.sort_by_key(|s| s.col);
            }
            sorted = true;
            decoded.push(std::mem::take(&mut line));
            i += 1;
        } else {
            integer(&mut i, &mut state, 0);
            let col = state[0];
            if col < last_col {
                sorted = false;
            }
            last_col = col;
            if !more(i) {
                line.push(Decoded { col, src: None });
                continue;
            }
            integer(&mut i, &mut state, 1);
            integer(&mut i, &mut state, 2);
            integer(&mut i, &mut state, 3);
            let mut name = None;
            if more(i) {
                integer(&mut i, &mut state, 4);
                name = Some(state[4]);
            }
            line.push(Decoded {
                col,
                src: Some((state[1], state[2], state[3], name)),
            });
        }
    }
    if !sorted {
        line.sort_by_key(|s| s.col);
    }
    decoded.push(line);
    decoded
}

/// `@jridgewell/resolve-uri`: `resolve(input, base)`, where a base that does not end in a slash is a
/// directory all the same.
pub fn resolve(input: &str, base: &str) -> String {
    let base = if !base.is_empty() && !base.ends_with('/') {
        format!("{base}/")
    } else {
        base.to_string()
    };
    resolve_url(input, &base)
}

struct Url {
    scheme: String,
    user: String,
    host: String,
    port: String,
    path: String,
    relative: bool,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `^([\w+.-]+:)\/\/` at the start of `s`: the scheme with its colon, and what follows the slashes.
fn split_scheme(s: &str) -> Option<(&str, &str)> {
    let n = s
        .find(|c: char| !(is_word(c) || matches!(c, '+' | '.' | '-')))
        .unwrap_or(s.len());
    if n == 0 {
        return None;
    }
    let rest = s[n..].strip_prefix(':')?;
    let rest = rest.strip_prefix("//")?;
    Some((&s[..=n], rest))
}

fn is_absolute_url(s: &str) -> bool {
    split_scheme(s).is_some()
}

fn parse_absolute_url(input: &str) -> Url {
    // `urlRegex`: scheme, user@, host, :port and the path up to `#` or `?`
    let (scheme, rest) = split_scheme(input).unwrap_or(("", input));
    let run = rest.find(['@', '/', '#', '?']).unwrap_or(rest.len());
    let (user, rest) = if rest[run..].starts_with('@') {
        (&rest[..=run], &rest[run + 1..])
    } else {
        ("", rest)
    };
    let h = rest.find([':', '/', '#', '?']).unwrap_or(rest.len());
    let host = &rest[..h];
    let rest = &rest[h..];
    let digits = rest.strip_prefix(':').map_or(0, |r| {
        r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len())
    });
    let (port, rest) = if digits > 0 {
        rest.split_at(digits + 1)
    } else {
        ("", rest)
    };
    let path = if rest.starts_with('/') {
        let e = rest.find(['#', '?']).unwrap_or(rest.len());
        &rest[..e]
    } else {
        "/"
    };
    Url {
        scheme: scheme.to_string(),
        user: user.to_string(),
        host: host.to_string(),
        port: port.to_string(),
        path: path.to_string(),
        relative: false,
    }
}

fn parse_file_url(input: &str) -> Url {
    // `^file:(?:\/\/((?![a-z]:)[^/]*)?)?(\/?.*)` without regard to case
    let mut rest = &input[input.char_indices().nth(5).map_or(input.len(), |(i, _)| i)..];
    let mut host = "";
    if let Some(r) = rest.strip_prefix("//") {
        rest = r;
        let mut cs = rest.chars();
        let drive =
            matches!((cs.next(), cs.next()), (Some(a), Some(':')) if a.is_ascii_alphabetic());
        if !drive {
            let e = rest.find('/').unwrap_or(rest.len());
            host = &rest[..e];
            rest = &rest[e..];
        }
    }
    // `.` stops at a line terminator
    let end = rest
        .find(['\n', '\r', '\u{2028}', '\u{2029}'])
        .unwrap_or(rest.len());
    let path = &rest[..end];
    Url {
        scheme: "file:".into(),
        user: String::new(),
        host: host.to_string(),
        port: String::new(),
        path: if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        },
        relative: false,
    }
}

fn parse_url(input: &str) -> Url {
    if input.starts_with("//") {
        let mut u = parse_absolute_url(&format!("http:{input}"));
        u.scheme.clear();
        return u;
    }
    if input.starts_with('/') {
        let mut u = parse_absolute_url(&format!("http://foo.com{input}"));
        u.scheme.clear();
        u.host.clear();
        return u;
    }
    if input.starts_with("file:") {
        return parse_file_url(input);
    }
    if is_absolute_url(input) {
        return parse_absolute_url(input);
    }
    let mut u = parse_absolute_url(&format!("http://foo.com/{input}"));
    u.scheme.clear();
    u.host.clear();
    u.relative = true;
    u
}

fn normalize_path(url: &mut Url) {
    let mut pieces: Vec<String> = url.path.split('/').map(str::to_string).collect();
    let mut pointer = 1;
    let mut positive = 0;
    let mut trailing = false;
    for i in 1..pieces.len() {
        let piece = pieces[i].clone();
        if piece.is_empty() {
            trailing = true;
            continue;
        }
        trailing = false;
        if piece == "." {
            continue;
        }
        if piece == ".." {
            if positive > 0 {
                trailing = true;
                positive -= 1;
                pointer -= 1;
            } else if url.relative {
                pieces[pointer] = piece;
                pointer += 1;
            }
            continue;
        }
        pieces[pointer] = piece;
        pointer += 1;
        positive += 1;
    }
    let mut path = String::new();
    for p in &pieces[1..pointer.max(1)] {
        path.push('/');
        path.push_str(p);
    }
    if path.is_empty() || (trailing && !path.ends_with("/..")) {
        path.push('/');
    }
    url.path = path;
}

fn strip_path_filename(path: &str) -> &str {
    if path.ends_with("/..") {
        return path;
    }
    match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "",
    }
}

fn merge_paths(url: &mut Url, base: &mut Url) {
    if !url.relative {
        return;
    }
    normalize_path(base);
    if url.path == "/" {
        url.path = base.path.clone();
    } else {
        url.path = format!("{}{}", strip_path_filename(&base.path), url.path);
    }
    url.relative = base.relative;
}

fn resolve_url(input: &str, base: &str) -> String {
    if input.is_empty() && base.is_empty() {
        return String::new();
    }
    let mut url = parse_url(input);
    if !base.is_empty() && url.scheme.is_empty() {
        let mut b = parse_url(base);
        url.scheme = b.scheme.clone();
        if url.host.is_empty() {
            url.user = b.user.clone();
            url.host = b.host.clone();
            url.port = b.port.clone();
        }
        merge_paths(&mut url, &mut b);
    }
    normalize_path(&mut url);
    if url.relative {
        let path = &url.path[1..];
        if path.is_empty() {
            return ".".into();
        }
        let keep = if base.is_empty() { input } else { base }.starts_with('.');
        return if !keep || path.starts_with('.') {
            path.to_string()
        } else {
            format!("./{path}")
        };
    }
    if url.scheme.is_empty() && url.host.is_empty() {
        return url.path;
    }
    format!(
        "{}//{}{}{}{}",
        url.scheme, url.user, url.host, url.port, url.path
    )
}

const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `encodeInteger`: the difference from the last value of the field, as a base-64 VLQ.
fn encode_integer(out: &mut String, state: &mut [i64; 5], j: usize, next: i64) {
    let diff = next - state[j];
    state[j] = next;
    let mut num: u64 = if diff < 0 {
        (((-diff) as u64) << 1) | 1
    } else {
        (diff as u64) << 1
    };
    loop {
        let mut clamped = (num & 0b11111) as usize;
        num >>= 5;
        if num > 0 {
            clamped |= 0b100000;
        }
        out.push(CHARS[clamped] as char);
        if num == 0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlq_of_small_numbers() {
        let mut out = String::new();
        let mut state = [0i64; 5];
        for (j, v) in [0, 1, 16, -1, 100].iter().enumerate() {
            let mut s = [0i64; 5];
            encode_integer(&mut out, &mut s, 0, *v);
            let _ = (j, &mut state);
        }
        assert_eq!(out, "ACgBDoG");
    }

    #[test]
    fn the_second_equal_segment_is_skipped() {
        let mut g = Generator::new(JsValue::Undef, JsValue::Undef);
        g.add_mapping((1, 0), Some("a.js"), (1, 0), None);
        g.add_mapping((1, 4), Some("a.js"), (1, 0), None);
        g.add_mapping((1, 8), Some("a.js"), (2, 1), None);
        assert_eq!(g.encode(), "AAAA,QACC");
    }
}

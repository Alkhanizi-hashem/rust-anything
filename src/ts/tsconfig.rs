//! `compilerOptions.paths` from the nearest `tsconfig.json`: import aliases like `~/utils`.

use std::path::Path;

use serde_json::Value;

/// Alias patterns, with targets as root-relative paths (`*` kept where the pattern had one).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathAliases {
    pub entries: Vec<(String, Vec<String>)>,
}

impl PathAliases {
    /// The tsconfig closest to `dir` (root-relative), walking up to the root.
    pub fn nearest(root: &Path, dir: &str) -> Self {
        let mut current = dir.trim_end_matches('/').to_string();
        loop {
            let candidate = if current.is_empty() {
                "tsconfig.json".to_string()
            } else {
                format!("{current}/tsconfig.json")
            };
            if root.join(&candidate).is_file() {
                return load(root, &candidate, 0)
                    .map(Config::into_aliases)
                    .unwrap_or_default();
            }
            if current.is_empty() {
                return Self::default();
            }
            current = current
                .rsplit_once('/')
                .map_or(String::new(), |(parent, _)| parent.to_string());
        }
    }

    /// Root-relative base paths an import specifier may point at, in tsconfig order.
    pub fn candidates(&self, specifier: &str) -> Vec<String> {
        let mut best: Option<(usize, &Vec<String>, String)> = None;
        for (pattern, targets) in &self.entries {
            let matched = match pattern.split_once('*') {
                Some((prefix, suffix)) => specifier
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_suffix(suffix))
                    .map(|star| (prefix.len(), star.to_string())),
                None => (pattern == specifier).then(|| (usize::MAX, String::new())),
            };
            // TS picks the pattern with the longest prefix.
            if let Some((weight, star)) = matched
                && best.as_ref().is_none_or(|(w, _, _)| weight > *w)
            {
                best = Some((weight, targets, star));
            }
        }
        best.map(|(_, targets, star)| targets.iter().map(|t| t.replacen('*', &star, 1)).collect())
            .unwrap_or_default()
    }
}

#[derive(Default)]
struct Config {
    base_url: Option<String>,
    paths: Option<Paths>,
}

struct Paths {
    dir: String,
    entries: Vec<(String, Vec<String>)>,
}

impl Config {
    fn overlay(&mut self, later: Self) {
        self.base_url = later.base_url.or(self.base_url.take());
        self.paths = later.paths.or(self.paths.take());
    }

    fn into_aliases(self) -> PathAliases {
        let Some(Paths { dir, mut entries }) = self.paths else {
            return PathAliases::default();
        };
        let base = self.base_url.unwrap_or(dir);
        for (_, targets) in &mut entries {
            for target in targets {
                *target = join(&base, target);
            }
        }
        PathAliases { entries }
    }
}

fn load(root: &Path, rel: &str, depth: usize) -> Option<Config> {
    let mut visited = std::collections::HashSet::new();
    let mut active = std::collections::HashSet::new();
    load_inner(root, rel, depth, &mut visited, &mut active)
}

fn load_inner(
    root: &Path,
    rel: &str,
    depth: usize,
    visited: &mut std::collections::HashSet<String>,
    active: &mut std::collections::HashSet<String>,
) -> Option<Config> {
    if depth > 8 || visited.len() >= 64 || !active.insert(rel.to_string()) {
        return None;
    }
    visited.insert(rel.to_string());
    let result = (|| {
        let candidate = root.join(rel);
        let root_canon = root.canonicalize().ok()?;
        let cand_canon = candidate.canonicalize().ok()?;
        if !cand_canon.starts_with(&root_canon) {
            return None;
        }
        let text = std::fs::read_to_string(&cand_canon).ok()?;
        let json: Value = json5::from_str(&text).ok()?;
        let dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
        let extends: Vec<&str> = match &json["extends"] {
            Value::String(s) => vec![s.as_str()],
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let mut config = Config::default();
        for parent in extends.into_iter().filter(|parent| parent.starts_with('.')) {
            let Some(mut target) = join_checked(dir, parent) else {
                continue;
            };
            if !target.ends_with(".json") {
                target.push_str(".json");
            }
            if let Some(parent) = load_inner(root, &target, depth + 1, visited, active) {
                config.overlay(parent);
            }
        }
        let options = &json["compilerOptions"];
        let paths = options["paths"].as_object().map(|paths| {
            let entries = paths
                .iter()
                .map(|(pattern, targets)| {
                    let targets = targets
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    (pattern.clone(), targets)
                })
                .collect();
            Paths {
                dir: dir.to_string(),
                entries,
            }
        });
        config.overlay(Config {
            base_url: options["baseUrl"]
                .as_str()
                .and_then(|base| join_checked(dir, base)),
            paths,
        });
        Some(config)
    })();
    active.remove(rel);
    result
}

/// `dir/rel`, with `.` and `..` collapsed; returns `None` if `..` escapes above root.
fn join_checked(dir: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// `dir/rel`, with `.` and `..` collapsed; root-relative.
fn join(dir: &str, rel: &str) -> String {
    join_checked(dir, rel).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_like_typescript() {
        let aliases = PathAliases {
            entries: vec![
                ("~/*".into(), vec!["src/*".into()]),
                (
                    "@lib/*".into(),
                    vec!["packages/lib/src/*".into(), "vendor/lib/*".into()],
                ),
                ("@lib/special".into(), vec!["src/special.ts".into()]),
            ],
        };
        assert_eq!(aliases.candidates("~/util/strings"), ["src/util/strings"]);
        assert_eq!(
            aliases.candidates("@lib/a"),
            ["packages/lib/src/a", "vendor/lib/a"]
        );
        assert_eq!(aliases.candidates("@lib/special"), ["src/special.ts"]);
        assert!(aliases.candidates("lodash").is_empty());
    }
}

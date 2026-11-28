//! Keeping the original clean: the oracle every recording and comparison trusts.
//!
//! `enable` puts a marked block in the original source files, and the original is then partly
//! Rust. A one-off `enable` on Terser's `lib/utils/index.js` was left on, and the clone every
//! comparison used as the original ran six of its helpers through Rust: a port was compared with
//! itself. `record`, `diff`, `gate`, `app record` and `app replay` look for these blocks first.
//! Recording refuses (the cases would be the port's, not the original's); comparing warns.
//! `RUST_ANYTHING_ALLOW_SWITCHED=1` goes ahead on purpose.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Result, bail};

use crate::walk::Canonical;

/// The variable that lets a command run on an original with units switched on.
pub const ALLOW: &str = "RUST_ANYTHING_ALLOW_SWITCHED";

const START: &str = ">>> rust-anything:";
const EXTENSIONS: [&str; 11] = [
    "js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "py", "ps1", "psm1",
];
/// Folders that hold dependencies or build output, never the original's own sources.
const SKIP: [&str; 3] = ["node_modules", "target", ".git"];
const BIGGEST: u64 = 8 << 20;

/// One `enable` block found in an original source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub file: PathBuf,
    /// The crate whose functions the block rebinds.
    pub crate_name: String,
    /// The crate folder `rust-anything disable` takes, when the block names one that exists.
    pub crate_dir: Option<PathBuf>,
}

/// What a command does when it finds blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Recording: the cases would be the port's.
    Refuse,
    /// Comparing: say so, and carry on.
    Warn,
}

/// The blocks `enable` left in the sources under `root`.
pub fn find(root: &Path) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut walk = crate::walk::filtered(root, |e| {
        !SKIP.contains(&e.file_name().to_string_lossy().as_ref())
    });
    for entry in walk.hidden(true).build().flatten() {
        let path = entry.path();
        let wanted = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.contains(&e));
        if !wanted || !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if entry.metadata().is_ok_and(|m| m.len() > BIGGEST) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in text.lines().filter(|l| l.contains(START)) {
            if let Some(block) = parse(path, line) {
                if !blocks.contains(&block) {
                    blocks.push(block);
                }
            }
        }
    }
    blocks.sort_by(|a, b| (&a.file, &a.crate_name).cmp(&(&b.file, &b.crate_name)));
    blocks
}

/// A block's first line: `// >>> rust-anything: <crate> is on. `rust-anything disable <at>` ...`.
fn parse(file: &Path, line: &str) -> Option<Block> {
    let rest = line.split_once(START)?.1.trim_start();
    let (crate_name, tail) = rest.split_once(" is on.")?;
    if crate_name.is_empty() || crate_name.contains(char::is_whitespace) {
        return None;
    }
    let crate_dir = tail
        .split_once("`rust-anything disable ")
        .and_then(|(_, t)| t.split_once('`'))
        .map(|(at, _)| file.parent().unwrap_or(Path::new(".")).join(at))
        .and_then(|dir| dir.canonical().ok())
        .filter(|dir| dir.join(crate::bridge::MANIFEST).is_file());
    Some(Block {
        file: file.to_path_buf(),
        crate_name: crate_name.to_string(),
        crate_dir,
    })
}

fn shown(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The files and crates, as `lib/index.js (utils-rs), ...`.
pub fn listed(root: &Path, blocks: &[Block]) -> String {
    let list: Vec<String> = blocks
        .iter()
        .map(|b| format!("{} ({})", shown(root, &b.file), b.crate_name))
        .collect();
    list.join(", ")
}

/// The commands that switch the blocks off: `rust-anything disable <crate>` where the block
/// names its crate, else `git checkout -- <file>`.
pub fn remedies(root: &Path, blocks: &[Block]) -> Vec<String> {
    let mut fixes: Vec<String> = Vec::new();
    for b in blocks {
        let fix = match &b.crate_dir {
            Some(dir) => format!(
                "rust-anything disable {}",
                crate::app::shell_quote(&dir.to_string_lossy())
            ),
            None => format!(
                "git checkout -- {}",
                crate::app::shell_quote(&shown(root, &b.file))
            ),
        };
        if !fixes.contains(&fix) {
            fixes.push(fix);
        }
    }
    fixes
}

/// The message: what is on, why it matters, the exact commands that switch it off.
pub fn message(command: &str, root: &Path, blocks: &[Block], rule: Rule) -> String {
    let list = listed(root, blocks);
    let fixes = remedies(root, blocks);
    let effect = match rule {
        Rule::Refuse => {
            "a recording made now holds the port's answers, not the original's, and every later comparison would agree with itself"
        }
        Rule::Warn => {
            "what it is compared with runs those functions in Rust, so a match proves less than it says"
        }
    };
    let how = match rule {
        Rule::Refuse => format!(
            "Switch them off first and switch them back on after: {}. To record anyway, set {ALLOW}=1.",
            fixes.join("; ")
        ),
        Rule::Warn => format!(
            "To compare with the original itself, switch them off first: {}. To silence this on purpose (`enable --check-app` replays the app with a unit on), set {ALLOW}=1.",
            fixes.join("; ")
        ),
    };
    format!(
        "{command}: the original is partly Rust: {} switched on in its sources ({}); {effect}. {how}",
        if blocks.len() == 1 {
            "1 unit is".to_string()
        } else {
            format!("{} blocks are", blocks.len())
        },
        list
    )
}

fn warned() -> &'static Mutex<BTreeSet<(String, PathBuf)>> {
    static WARNED: OnceLock<Mutex<BTreeSet<(String, PathBuf)>>> = OnceLock::new();
    WARNED.get_or_init(Mutex::default)
}

/// Looks for `enable` blocks under `root` before `command` trusts it as the original. `own` is a
/// crate whose block the command's kill switch already neutralizes (a recording or diff of that
/// unit runs the original with it set). Refuses or warns by `rule`; a warning prints once per
/// command and folder in a process. `RUST_ANYTHING_ALLOW_SWITCHED=1` skips the check.
pub fn guard(command: &str, root: &Path, own: Option<&str>, rule: Rule) -> Result<()> {
    if std::env::var_os(ALLOW).is_some_and(|v| !v.is_empty() && v != "0") {
        return Ok(());
    }
    let root = root.canonical().unwrap_or_else(|_| root.to_path_buf());
    let blocks: Vec<Block> = find(&root)
        .into_iter()
        .filter(|b| Some(b.crate_name.as_str()) != own)
        .collect();
    if blocks.is_empty() {
        return Ok(());
    }
    let text = message(command, &root, &blocks, rule);
    match rule {
        Rule::Refuse => bail!("{text}"),
        Rule::Warn => {
            let first = warned()
                .lock()
                .map(|mut w| w.insert((command.to_string(), root.clone())))
                .unwrap_or(true);
            if first {
                eprintln!("warning: {text}");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_start_line_names_its_crate_and_the_folder_to_disable() {
        let dir = std::env::temp_dir().join(format!("ra-oracle-parse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let krate = dir.join("rust/utils-rs");
        std::fs::create_dir_all(&krate).unwrap();
        std::fs::write(krate.join(crate::bridge::MANIFEST), "{}").unwrap();
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let file = dir.join("lib/index.js");
        let line = "// >>> rust-anything: utils-rs is on. `rust-anything disable ../rust/utils-rs` removes this block.";
        let block = parse(&file, line).unwrap();
        assert_eq!(block.crate_name, "utils-rs");
        assert_eq!(block.crate_dir.unwrap(), krate.canonical().unwrap());
        assert!(parse(&file, "// >>> rust-anything: x").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_message_names_the_files_and_the_commands() {
        let root = Path::new("/repo");
        let blocks = [Block {
            file: PathBuf::from("/repo/lib/utils/index.js"),
            crate_name: "utils-rs".into(),
            crate_dir: None,
        }];
        let text = message("app record", root, &blocks, Rule::Refuse);
        assert!(text.contains("lib/utils/index.js (utils-rs)"), "{text}");
        assert!(
            text.contains("git checkout -- lib/utils/index.js"),
            "{text}"
        );
        assert!(text.contains(ALLOW), "{text}");
    }
}

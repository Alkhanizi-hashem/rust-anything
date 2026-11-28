//! The part of `commander` 2.20.3 (`node_modules/commander/index.js`) that `lib/cli.js` uses:
//! option declaration (`-s, --long <required>`, `[optional]`, `--no-x`, coercion functions and
//! defaults), `-abc` short flag groups, `--opt=value`, `--`, unknown-option handling, `--version`,
//! `--help` and its text, with every `process.exit` and `console.error` of the original.
//!
//! Not ported because `bin/terser` never reaches it: sub-commands (`command()`, executables,
//! aliases, `action`), `description()`, `usage()` overrides and `allowUnknownOption`.
use crate::js;
use crate::jsvalue::{JsValue, Obj, Thrown};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;

/// What stops a run early: `process.exit(code)` or an exception nothing catches.
pub enum Abort {
    Exit(i32),
    Throw(Thrown),
}

impl From<Thrown> for Abort {
    fn from(t: Thrown) -> Abort {
        Abort::Throw(t)
    }
}

pub type CResult<T> = Result<T, Abort>;

/// The process's stdin, stdout and stderr. Buffered for tests, written through for the binary.
pub struct Io {
    out: RefCell<String>,
    err: RefCell<String>,
    passthrough: bool,
    stdin: RefCell<Option<Box<dyn Read>>>,
}

impl Io {
    /// Collects output in memory; `stdin` is what the program reads.
    pub fn buffered(stdin: impl Read + 'static) -> Rc<Io> {
        Rc::new(Io {
            out: RefCell::new(String::new()),
            err: RefCell::new(String::new()),
            passthrough: false,
            stdin: RefCell::new(Some(Box::new(stdin))),
        })
    }
    /// The real process streams.
    pub fn real() -> Rc<Io> {
        Rc::new(Io {
            out: RefCell::new(String::new()),
            err: RefCell::new(String::new()),
            passthrough: true,
            stdin: RefCell::new(Some(Box::new(std::io::stdin()))),
        })
    }
    /// `process.stdout.write(text)`.
    pub fn write_out(&self, text: &str) {
        if self.passthrough {
            let mut o = std::io::stdout().lock();
            let _ = o.write_all(js::encode(text).as_bytes());
            let _ = o.flush();
        } else {
            self.out.borrow_mut().push_str(&js::encode(text));
        }
    }
    /// `process.stderr.write(text)`.
    pub fn write_err(&self, text: &str) {
        if self.passthrough {
            let mut o = std::io::stderr().lock();
            let _ = o.write_all(js::encode(text).as_bytes());
            let _ = o.flush();
        } else {
            self.err.borrow_mut().push_str(&js::encode(text));
        }
    }
    /// `console.log(text)`.
    pub fn log(&self, text: &str) {
        self.write_out(text);
        self.write_out("\n");
    }
    /// `console.error(text)`.
    pub fn error(&self, text: &str) {
        self.write_err(text);
        self.write_err("\n");
    }
    pub fn take_out(&self) -> String {
        std::mem::take(&mut self.out.borrow_mut())
    }
    pub fn take_err(&self) -> String {
        std::mem::take(&mut self.err.borrow_mut())
    }
    /// All of stdin, decoded as UTF-8 the way `setEncoding("utf8")` does (bad bytes become U+FFFD).
    pub fn read_stdin(&self) -> String {
        let mut buf = Vec::new();
        if let Some(mut r) = self.stdin.borrow_mut().take() {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).into_owned()
    }
}

/// A coercion function: `(value, previous)` to the new value.
pub type Coerce = Rc<dyn Fn(&JsValue, &JsValue) -> CResult<JsValue>>;

pub struct OptionDef {
    pub flags: String,
    pub required: bool,
    pub optional: bool,
    pub bool_: bool,
    pub short: Option<String>,
    pub long: String,
    pub description: String,
    pub default_value: JsValue,
    coerce: Option<Coerce>,
}

fn split_flags(flags: &str) -> Vec<String> {
    // flags.split(/[ ,|]+/)
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_sep = false;
    for c in flags.chars() {
        if matches!(c, ' ' | ',' | '|') {
            if !in_sep {
                parts.push(std::mem::take(&mut cur));
                in_sep = true;
            }
        } else {
            in_sep = false;
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
}

impl OptionDef {
    fn new(flags: &str, description: &str) -> OptionDef {
        let mut parts = split_flags(flags);
        let mut short = None;
        if parts.len() > 1 && !parts[1].starts_with(['[', '<']) {
            short = Some(parts.remove(0));
        }
        let long = parts.remove(0);
        OptionDef {
            flags: flags.to_string(),
            required: flags.contains('<'),
            optional: flags.contains('['),
            bool_: !flags.contains("-no-"),
            short,
            long,
            description: description.to_string(),
            default_value: JsValue::Undef,
            coerce: None,
        }
    }
    /// `Option.prototype.name`: `long.replace('--', '').replace('no-', '')`.
    pub fn name(&self) -> String {
        self.long.replacen("--", "", 1).replacen("no-", "", 1)
    }
    /// `Option.prototype.attributeName`: camel case.
    pub fn attribute_name(&self) -> String {
        let name = self.name();
        let mut words = name.split('-');
        let mut out = words.next().unwrap_or("").to_string();
        for w in words {
            let mut cs = w.chars();
            if let Some(f) = cs.next() {
                out.extend(f.to_uppercase());
                out.push_str(cs.as_str());
            }
        }
        out
    }
    fn is(&self, arg: &str) -> bool {
        self.short.as_deref() == Some(arg) || self.long == arg
    }
}

struct ArgSpec {
    required: bool,
    name: String,
    variadic: bool,
}

enum Listener {
    /// `option:<name>` handler of the option at this index.
    Option { event: String, index: usize },
    /// The `version()` handler: print and exit.
    Version { event: String },
}

pub struct Command {
    io: Rc<Io>,
    name: String,
    version: Option<String>,
    version_name: Option<String>,
    options: Vec<OptionDef>,
    args_spec: Vec<ArgSpec>,
    listeners: Vec<Listener>,
    /// The attributes commander sets on the command (`program.compress`...).
    pub values: Obj,
    /// `program.rawArgs`.
    pub raw_args: Vec<String>,
    /// `program.args`.
    pub args: Vec<String>,
    help_override: Option<Rc<dyn Fn() -> String>>,
}

/// `s.split('')`: one string per UTF-16 unit.
fn split_units(s: &str) -> Vec<String> {
    js::units(s).iter().map(|u| js::from_units(&[*u])).collect()
}

fn pad(s: &str, width: usize) -> String {
    let len = width.saturating_sub(js::length(s));
    format!("{s}{}", " ".repeat(len))
}

impl Command {
    pub fn new(io: Rc<Io>, name: &str) -> Command {
        Command {
            io,
            name: name.to_string(),
            version: None,
            version_name: None,
            options: Vec::new(),
            args_spec: Vec::new(),
            listeners: Vec::new(),
            values: Obj::new(),
            raw_args: Vec::new(),
            args: Vec::new(),
            help_override: None,
        }
    }

    /// `program.version(str)`.
    pub fn version(&mut self, text: &str) {
        self.version = Some(text.to_string());
        let opt = OptionDef::new("-V, --version", "output the version number");
        let name = opt
            .long
            .get(2..)
            .filter(|n| !n.is_empty())
            .unwrap_or("version")
            .to_string();
        self.version_name = Some(name.clone());
        self.options.push(opt);
        self.listeners.push(Listener::Version {
            event: format!("option:{name}"),
        });
    }

    /// `program.arguments("[files...]")`.
    pub fn arguments(&mut self, desc: &str) {
        for arg in desc.split(' ').filter(|a| !a.is_empty()) {
            let mut required = false;
            let mut name = String::new();
            match arg.chars().next() {
                Some('<') => {
                    required = true;
                    name = js::slice(arg, 1, js::length(arg) - 1);
                }
                Some('[') => name = js::slice(arg, 1, js::length(arg) - 1),
                _ => {}
            }
            let mut variadic = false;
            if js::length(&name) > 3 && name.ends_with("...") {
                variadic = true;
                name = js::slice(&name, 0, js::length(&name) - 3);
            }
            if !name.is_empty() {
                self.args_spec.push(ArgSpec {
                    required,
                    name,
                    variadic,
                });
            }
        }
    }

    /// `program.option(flags, description, fn)` (a function as third argument).
    pub fn option(&mut self, flags: &str, description: &str, coerce: Option<Coerce>) {
        let mut opt = OptionDef::new(flags, description);
        let name = opt.attribute_name();
        // preassign a default only for --no-*, [optional] or <required>
        if !opt.bool_ || opt.optional || opt.required {
            let mut default_value = JsValue::Undef;
            if !opt.bool_ {
                default_value = JsValue::Bool(true);
            }
            if !default_value.is_undef() {
                self.values.set(&name, default_value.clone());
                opt.default_value = default_value;
            }
        }
        opt.coerce = coerce;
        self.listeners.push(Listener::Option {
            event: format!("option:{}", opt.name()),
            index: self.options.len(),
        });
        self.options.push(opt);
    }

    /// Replaces `helpInformation` (what `lib/cli.js` does for `ast` and `options`).
    pub fn set_help_information(&mut self, f: Rc<dyn Fn() -> String>) {
        self.help_override = Some(f);
    }

    fn option_for(&self, arg: &str) -> Option<usize> {
        self.options.iter().position(|o| o.is(arg))
    }

    fn humanize(arg: &ArgSpec) -> String {
        let name = format!("{}{}", arg.name, if arg.variadic { "..." } else { "" });
        if arg.required {
            format!("<{name}>")
        } else {
            format!("[{name}]")
        }
    }

    fn usage(&self) -> String {
        let mut u = String::from("[options]");
        if !self.args_spec.is_empty() {
            u.push(' ');
            u.push_str(
                &self
                    .args_spec
                    .iter()
                    .map(Self::humanize)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        u
    }

    fn pad_width(&self) -> usize {
        self.options
            .iter()
            .map(|o| js::length(&o.flags))
            .chain(std::iter::once("-h, --help".len()))
            .max()
            .unwrap_or(0)
    }

    fn option_help(&self) -> String {
        let width = self.pad_width();
        let mut lines: Vec<String> = self
            .options
            .iter()
            .map(|o| {
                let mut line = format!("{}  {}", pad(&o.flags, width), o.description);
                if o.bool_ && !o.default_value.is_undef() {
                    line.push_str(&format!(
                        " (default: {})",
                        crate::jsvalue::json_stringify(&o.default_value, 0).unwrap_or_default()
                    ));
                }
                line
            })
            .collect();
        lines.push(format!(
            "{}  output usage information",
            pad("-h, --help", width)
        ));
        lines.join("\n")
    }

    /// `Command.prototype.helpInformation`.
    pub fn help_information(&self) -> String {
        if let Some(f) = &self.help_override {
            return f();
        }
        let usage = format!("Usage: {} {}", self.name, self.usage());
        let options: String = self
            .option_help()
            .split('\n')
            .map(|l| format!("  {l}"))
            .collect::<Vec<_>>()
            .join("\n");
        [usage.as_str(), "", "Options:", options.as_str(), ""].join("\n")
    }

    fn output_help(&self) {
        self.io.write_out(&self.help_information());
    }

    fn output_help_if_necessary(&self, options: &[String]) -> CResult<()> {
        for o in options {
            if o == "--help" || o == "-h" {
                self.output_help();
                return Err(Abort::Exit(0));
            }
        }
        Ok(())
    }

    fn unknown_option(&self, flag: &str) -> CResult<()> {
        self.io.error(&format!("error: unknown option `{flag}'"));
        Err(Abort::Exit(1))
    }

    fn option_missing_argument(&self, index: usize) -> CResult<()> {
        self.io.error(&format!(
            "error: option `{}' argument missing",
            self.options[index].flags
        ));
        Err(Abort::Exit(1))
    }

    /// `Command.prototype.normalize`: `-abc` to `-a -b -c`, `--opt=value` to `--opt value`.
    fn normalize(&self, args: &[String]) -> Vec<String> {
        let mut ret: Vec<String> = Vec::new();
        let mut last_opt: Option<usize> = None;
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                last_opt = self.option_for(&args[i - 1]);
            }
            let mut chars = arg.chars();
            let c0 = chars.next();
            let c1 = chars.next();
            if arg == "--" {
                ret.extend(args[i..].iter().cloned());
                break;
            } else if last_opt.is_some_and(|o| self.options[o].required) {
                ret.push(arg.clone());
            } else if c1.is_some() && c0 == Some('-') && c1 != Some('-') {
                for unit in split_units(&js::slice(arg, 1, js::length(arg))) {
                    ret.push(format!("-{unit}"));
                }
            } else if arg.starts_with("--") && arg.contains('=') {
                let index = arg.find('=').unwrap_or(0);
                ret.push(arg[..index].to_string());
                ret.push(arg[index + 1..].to_string());
            } else {
                ret.push(arg.clone());
            }
        }
        ret
    }

    /// `self[name]` of the option handler.
    fn current(&self, name: &str) -> JsValue {
        self.values.at(name)
    }

    /// The `option:<name>` listeners, in registration order.
    fn emit_option(&mut self, oname: &str, val: JsValue) -> CResult<()> {
        let event = format!("option:{oname}");
        let handlers: Vec<(Option<usize>, bool)> = self
            .listeners
            .iter()
            .filter_map(|l| match l {
                Listener::Option { event: e, index } if *e == event => Some((Some(*index), false)),
                Listener::Version { event: e } if *e == event => Some((None, true)),
                _ => None,
            })
            .collect();
        for (index, is_version) in handlers {
            if is_version {
                if let Some(v) = &self.version {
                    self.io.write_out(&format!("{v}\n"));
                }
                return Err(Abort::Exit(0));
            }
            let Some(index) = index else { continue };
            let (name, bool_, default_value, coerce) = {
                let o = &self.options[index];
                (
                    o.attribute_name(),
                    o.bool_,
                    o.default_value.clone(),
                    o.coerce.clone(),
                )
            };
            let mut val = val.clone();
            // coercion
            if !matches!(val, JsValue::Null)
                && let Some(f) = &coerce
            {
                let cur = self.current(&name);
                let prev = if cur.is_undef() {
                    default_value.clone()
                } else {
                    cur
                };
                val = f(&val, &prev)?;
            }
            let cur = self.current(&name);
            // unassigned or bool
            if matches!(cur, JsValue::Bool(_) | JsValue::Undef) {
                if val.is_nullish() {
                    let v = if bool_ {
                        if default_value.truthy() {
                            default_value.clone()
                        } else {
                            JsValue::Bool(true)
                        }
                    } else {
                        JsValue::Bool(false)
                    };
                    self.values.set(&name, v);
                } else {
                    self.values.set(&name, val);
                }
            } else if !matches!(val, JsValue::Null) {
                self.values.set(&name, val);
            }
        }
        Ok(())
    }

    /// `Command.prototype.parseOptions`: returns the non-option arguments and the unknown options.
    fn parse_options(&mut self, argv: &[String]) -> CResult<(Vec<String>, Vec<String>)> {
        let mut args = Vec::new();
        let mut unknown = Vec::new();
        let mut literal = false;
        let mut i = 0;
        while i < argv.len() {
            let arg = &argv[i];
            if literal {
                args.push(arg.clone());
                i += 1;
                continue;
            }
            if arg == "--" {
                literal = true;
                i += 1;
                continue;
            }
            if let Some(index) = self.option_for(arg) {
                let (required, optional, name) = {
                    let o = &self.options[index];
                    (o.required, o.optional, o.name())
                };
                if required {
                    i += 1;
                    let Some(value) = argv.get(i) else {
                        return self.option_missing_argument(index).map(|_| (args, unknown));
                    };
                    self.emit_option(&name, JsValue::str(value))?;
                } else if optional {
                    let next = argv.get(i + 1);
                    let val = match next {
                        Some(a) if !(a.starts_with('-') && a != "-") => {
                            i += 1;
                            JsValue::str(a)
                        }
                        _ => JsValue::Null,
                    };
                    self.emit_option(&name, val)?;
                } else {
                    self.emit_option(&name, JsValue::Undef)?;
                }
                i += 1;
                continue;
            }
            // looks like an option
            if arg.chars().nth(1).is_some() && arg.starts_with('-') {
                unknown.push(arg.clone());
                // If the next argument looks like it might be an argument for this option, pass it on.
                if let Some(next) = argv.get(i + 1)
                    && !next.starts_with('-')
                {
                    unknown.push(next.clone());
                    i += 1;
                }
                i += 1;
                continue;
            }
            args.push(arg.clone());
            i += 1;
        }
        Ok((args, unknown))
    }

    /// `program.parse(argv)` for a command with no sub-commands. `argv[0]` and `argv[1]` are the
    /// interpreter and the script, as in `process.argv`.
    pub fn parse(&mut self, argv: &[String]) -> CResult<()> {
        self.raw_args = argv.to_vec();
        let normalized = self.normalize(&argv[2.min(argv.len())..]);
        let (args, unknown) = self.parse_options(&normalized)?;
        self.args = args.clone();
        // parseArgs: with arguments the (absent) `command:*` listeners do nothing, and unknown
        // options go unnoticed; without them help and unknown options are handled.
        if args.is_empty() {
            self.output_help_if_necessary(&unknown)?;
            if let Some(first) = unknown.first() {
                self.unknown_option(first)?;
            }
        }
        Ok(())
    }

    /// `program.<name>`.
    pub fn get(&self, name: &str) -> JsValue {
        self.values.at(name)
    }
    /// `name in program`.
    pub fn has(&self, name: &str) -> bool {
        self.values.has(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program() -> (Command, Rc<Io>) {
        let io = Io::buffered(std::io::empty());
        let mut p = Command::new(io.clone(), "terser");
        p.version("terser 1.0.0");
        p.option("-c, --compress [options]", "Enable compressor.", None);
        p.option("-o, --output <file>", "Output file.", None);
        p.option("--rename", "Force symbol expansion.", None);
        p.option("--no-rename", "Disable symbol expansion.", None);
        p.arguments("[files...]");
        (p, io)
    }

    fn argv(a: &[&str]) -> Vec<String> {
        ["node", "terser"]
            .iter()
            .chain(a.iter())
            .map(|s| s.to_string())
            .collect()
    }

    #[test]
    fn grouped_short_flags_and_equals() {
        let (mut p, _io) = program();
        assert!(p.parse(&argv(&["-co", "x.js", "--output=y"])).is_ok());
        assert_eq!(p.get("output").as_str(), Some("y"));
        assert!(p.get("compress").is_true());
        assert!(p.args.is_empty());
    }

    #[test]
    fn rename_pair_quirk() {
        let (mut p, _io) = program();
        assert!(p.parse(&argv(&["--rename"])).is_ok());
        assert!(matches!(p.get("rename"), JsValue::Bool(false)));
    }

    #[test]
    fn unknown_option_exits() {
        let (mut p, io) = program();
        assert!(matches!(p.parse(&argv(&["--nope"])), Err(Abort::Exit(1))));
        assert_eq!(io.take_err(), "error: unknown option `--nope'\n");
        let (mut p, io) = program();
        assert!(p.parse(&argv(&["file.js", "--nope"])).is_ok());
        assert_eq!(io.take_err(), "");
    }
}

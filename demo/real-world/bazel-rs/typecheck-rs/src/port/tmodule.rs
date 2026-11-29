//! The module the dump runs against (`TypeCheckDump.TypedModule`): names with scopes, types for the
//! symbols, type constructors, and the modules `load` can read.

use super::resolver::{Lookup, Scope};
use super::types::*;
use std::rc::Rc;

pub const UNIVERSALS: &[&str] = &[
    "None",
    "True",
    "False",
    "len",
    "print",
    "range",
    "str",
    "int",
    "list",
    "dict",
    "type",
    "fail",
    "Any",
    "object",
    "Never",
    "bool",
    "float",
    "set",
    "tuple",
    "Collection",
    "Sequence",
    "Mapping",
    "Callable",
    "Type",
];
pub const PREDECLARED: &[&str] = &["native", "glob", "select", "depset", "provider", "struct"];
pub const GLOBALS: &[&str] = &["G1", "G2", "existing"];

/// Every name of the module, in the order its candidates are offered.
pub const CANDIDATES: &[&str] = &[
    "None",
    "True",
    "False",
    "len",
    "print",
    "range",
    "str",
    "int",
    "list",
    "dict",
    "type",
    "fail",
    "Any",
    "object",
    "Never",
    "bool",
    "float",
    "set",
    "tuple",
    "Collection",
    "Sequence",
    "Mapping",
    "Callable",
    "Type",
    "native",
    "glob",
    "select",
    "depset",
    "provider",
    "struct",
    "G1",
    "G2",
    "existing",
];

pub fn resolve(name: &str) -> Lookup {
    if UNIVERSALS.contains(&name) {
        Lookup::Scope(Scope::Universal)
    } else if PREDECLARED.contains(&name) {
        Lookup::Scope(Scope::Predeclared)
    } else if GLOBALS.contains(&name) {
        Lookup::Scope(Scope::Global)
    } else {
        Lookup::Undefined {
            message: format!("name '{name}' is not defined"),
            candidates: if name.starts_with("nocand") {
                None
            } else {
                Some(CANDIDATES.iter().map(|c| c.to_string()).collect())
            },
        }
    }
}

fn simple(returns: Ty, params: Vec<Ty>) -> Option<Ty> {
    simple_callable(params, false, returns).ok()
}

fn variadic(returns: Ty) -> Option<Ty> {
    simple_callable(vec![], true, returns).ok()
}

pub fn predeclared_type(name: &str) -> Option<Ty> {
    match name {
        "native" => Some(partial_struct(vec![])),
        "glob" => simple(list(str_()), vec![list(str_())]),
        "select" => simple(any(), vec![dict(str_(), any())]),
        "depset" | "provider" => variadic(any()),
        "struct" => variadic(any_struct()),
        _ => None,
    }
}

pub fn universal_type(name: &str) -> Option<Ty> {
    match name {
        "None" => Some(none()),
        "True" | "False" => Some(bool_()),
        "len" => simple(int(), vec![collection(any())]),
        "print" => variadic(none()),
        "range" => simple(list(int()), vec![int()]),
        "str" => simple(str_(), vec![any()]),
        "int" => simple(int(), vec![any()]),
        "bool" => simple(bool_(), vec![any()]),
        "float" => simple(float(), vec![any()]),
        "list" => simple(list(any()), vec![any()]),
        "set" => simple(set(any()), vec![any()]),
        "tuple" => simple(homogeneous_tuple_of_any(), vec![any()]),
        "dict" => variadic(dict(any(), any())),
        "type" => simple(type_(), vec![any()]),
        "fail" => variadic(never()),
        _ => Some(type_()),
    }
}

/// What `getTypeConstructor(name)` does.
pub enum Constructor {
    Found(Rc<Ctor>),
    NotAType,
    Undefined {
        message: String,
        candidates: Option<Vec<String>>,
    },
}

pub fn type_constructor(name: &str) -> Constructor {
    if name == "struct" || TYPE_UNIVERSE.contains(&name) {
        return Constructor::Found(Rc::new(Ctor::Builtin(name.to_string())));
    }
    if CANDIDATES.contains(&name) {
        return Constructor::NotAType;
    }
    Constructor::Undefined {
        message: format!("type '{name}' is not defined"),
        candidates: if name.starts_with("nocand") {
            None
        } else {
            let mut names: Vec<String> = TYPE_UNIVERSE.iter().map(|s| s.to_string()).collect();
            names.push("struct".into());
            Some(names)
        },
    }
}

/// `TypeTagger.LoadableModule`: the exports of a module with their types and type constructors.
pub struct Exports {
    pub names: Vec<&'static str>,
    pub types: Vec<(&'static str, Ty)>,
    pub constructors: Vec<(&'static str, Rc<Ctor>)>,
}

impl Exports {
    pub fn export_type(&self, name: &str) -> Option<Ty> {
        self.types
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| t.clone())
    }

    pub fn export_constructor(&self, name: &str) -> Option<Rc<Ctor>> {
        self.constructors
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| c.clone())
    }
}

/// The loader of the dump: `m1` and `m2` exist.
pub fn load(name: &str) -> Option<Exports> {
    match name {
        "m1" => Some(Exports {
            names: vec!["func", "value", "Alias", "bare", "other"],
            types: vec![
                ("func", simple(int(), vec![str_()])?),
                ("value", int()),
                ("Alias", type_()),
                ("other", type_()),
            ],
            constructors: vec![
                ("Alias", Rc::new(Ctor::Wrap("Alias".into(), list(int())))),
                (
                    "other",
                    Rc::new(Ctor::Wrap("other".into(), dict(str_(), int()))),
                ),
            ],
        }),
        "m2" => Some(Exports {
            names: vec![],
            types: vec![],
            constructors: vec![],
        }),
        _ => None,
    }
}

/// The fields of the builtin types (`TypesDump.CONTEXT`).
pub struct DumpContext;

impl Context for DumpContext {
    fn str_field(&self, name: &str) -> Option<Ty> {
        match name {
            "upper" => simple(str_(), vec![]),
            "join" => simple(str_(), vec![sequence(str_())]),
            "size" => Some(int()),
            _ => None,
        }
    }
    fn list_field(&self, name: &str) -> Option<Ty> {
        match name {
            "append" => simple(none(), vec![any()]),
            "count" => simple(int(), vec![any()]),
            _ => None,
        }
    }
    fn dict_field(&self, name: &str) -> Option<Ty> {
        match name {
            "keys" => simple(list(any()), vec![]),
            "get" => simple(any(), vec![any()]),
            _ => None,
        }
    }
    fn set_field(&self, name: &str) -> Option<Ty> {
        match name {
            "add" => simple(none(), vec![any()]),
            _ => None,
        }
    }
}

//! `Resolver` facts the tagger and the checker read, and the `TypeTable` they fill.

use super::resolver::{Binding, FunctionInfo, Scope};
use super::types::*;
use std::collections::HashMap;
use std::rc::Rc;

/// What the resolver found: bindings by index, the binding of each identifier, and the functions.
pub struct Info {
    pub bindings: Vec<Binding>,
    pub ident_binding: Vec<Option<usize>>,
    pub functions: Vec<FunctionInfo>,
    /// The function of each def (`'d'`) and lambda (`'l'`), by kind and start offset.
    pub function_of: HashMap<(char, usize), usize>,
    /// For each function, whether each of its parameters is mandatory, in the order of
    /// `Resolver.Function.getParameters` (ordinary and keyword-only ones, then `*args`, then `**kwargs`).
    pub mandatory: Vec<Vec<bool>>,
}

impl Info {
    pub fn toplevel(&self) -> usize {
        self.functions.len() - 1
    }

    pub fn function_id(&self, f: usize) -> usize {
        self.functions[f].function_id
    }

    /// `getNumNonResidualParameters`.
    pub fn num_non_residual(&self, f: usize) -> usize {
        let fi = &self.functions[f];
        self.mandatory[f].len() - usize::from(fi.has_kwargs) - usize::from(fi.has_varargs)
    }

    /// `getNumOrdinaryParameters`.
    pub fn num_ordinary(&self, f: usize) -> usize {
        self.num_non_residual(f) - self.functions[f].num_keyword_only
    }

    pub fn param_names(&self, f: usize) -> Vec<String> {
        self.functions[f]
            .param_names
            .iter()
            .map(|n| {
                n.as_ref()
                    .map(|u| String::from_utf16_lossy(u))
                    .unwrap_or_default()
            })
            .collect()
    }

    /// `MandatoryParamIndices.fromParameters`.
    pub fn mandatory_indices(&self, f: usize) -> Vec<usize> {
        (0..self.num_non_residual(f))
            .filter(|&i| self.mandatory[f][i])
            .collect()
    }

    /// `Types.allAnyFunction`.
    pub fn all_any_function(&self, f: usize) -> R<Ty> {
        let fi = &self.functions[f];
        let nonres = self.num_non_residual(f);
        general_callable_with(
            self.param_names(f)[..nonres].to_vec(),
            None,
            0,
            self.num_ordinary(f) as i64,
            self.mandatory_indices(f),
            fi.has_varargs.then(any),
            fi.has_kwargs.then(any),
            any(),
        )
    }
}

#[derive(Clone)]
pub enum Slot {
    Empty,
    Ty(Ty),
    /// An unannotated function: its type is computed from the resolver's function.
    Func(usize),
}

pub fn illegal_state() -> Exc {
    Exc {
        class: "IllegalStateException",
        message: "null".into(),
    }
}

pub fn illegal_arg() -> Exc {
    Exc {
        class: "IllegalArgumentException",
        message: "null".into(),
    }
}

/// `TypeTable`.
pub struct TypeTable {
    num_functions: usize,
    globals_declared: Option<Vec<Slot>>,
    num_globals: usize,
    binding_types: Vec<Slot>,
    constructors: Option<Vec<(usize, Rc<Ctor>)>>,
    annotated: Option<Vec<Option<Ty>>>,
    uses_type_syntax: Vec<bool>,
    /// The errors, as the offset of their location and the message.
    pub errors: Vec<(usize, String)>,
    typed_only: Vec<usize>,
}

impl TypeTable {
    pub fn new(info: &Info) -> TypeTable {
        let top = &info.functions[info.toplevel()];
        TypeTable {
            num_functions: top.function_id + 1,
            globals_declared: None,
            num_globals: top.globals.len(),
            binding_types: vec![Slot::Empty; top.num_bindings_in_file.max(0) as usize],
            constructors: None,
            annotated: None,
            uses_type_syntax: vec![false; top.function_id + 1],
            errors: Vec::new(),
            typed_only: Vec::new(),
        }
    }

    pub fn add_error(&mut self, offset: usize, message: String) {
        self.errors.push((offset, message));
    }

    pub fn add_error_relevant_only_in_typed_code(&mut self, offset: usize, message: String) {
        self.add_error(offset, message);
        self.typed_only.push(self.errors.len() - 1);
    }

    fn visible_errors(&self) -> Vec<&(usize, String)> {
        let hide = !self.toplevel_uses_type_syntax()
            && !self.errors.is_empty()
            && !self.typed_only.is_empty();
        self.errors
            .iter()
            .enumerate()
            .filter(|(i, _)| !hide || !self.typed_only.contains(i))
            .map(|(_, e)| e)
            .collect()
    }

    pub fn errors(&self) -> Vec<(usize, String)> {
        self.visible_errors().into_iter().cloned().collect()
    }

    pub fn ok(&self) -> bool {
        self.errors.is_empty() || self.visible_errors().is_empty()
    }

    fn set_declared_internal(&mut self, b: &Binding, slot: Slot) {
        self.binding_types[b.id] = slot.clone();
        if b.scope == Scope::Global {
            let want = !matches!(slot, Slot::Empty) || self.globals_declared.is_some();
            if want {
                let n = self.num_globals;
                let g = self
                    .globals_declared
                    .get_or_insert_with(|| vec![Slot::Empty; n]);
                g[b.index] = slot;
            }
        }
    }

    pub fn set_declared_type(&mut self, b: &Binding, t: Ty) {
        self.set_declared_internal(b, Slot::Ty(t));
    }

    pub fn set_unannotated_function_type(&mut self, b: &Binding, f: usize) {
        self.set_declared_internal(b, Slot::Func(f));
    }

    pub fn set_annotated_function_type(&mut self, info: &Info, b: &Binding, f: usize, t: Ty) {
        self.set_declared_internal(b, Slot::Ty(t.clone()));
        let n = self.num_functions;
        let a = self.annotated.get_or_insert_with(|| vec![None; n]);
        a[info.function_id(f)] = Some(t);
    }

    pub fn clear_declared_type(&mut self, b: &Binding) {
        self.set_declared_internal(b, Slot::Empty);
    }

    pub fn has_binding_type(&self, b: &Binding) -> bool {
        !matches!(self.binding_types[b.id], Slot::Empty)
    }

    pub fn set_inferred_type(&mut self, b: &Binding, t: Ty) {
        self.binding_types[b.id] = Slot::Ty(t);
    }

    pub fn set_annotated_type(&mut self, info: &Info, f: usize, t: Ty) {
        let n = self.num_functions;
        let a = self.annotated.get_or_insert_with(|| vec![None; n]);
        a[info.function_id(f)] = Some(t);
    }

    /// `setTypeConstructor`; the caller checked the binding is a global or a file-level local.
    pub fn set_type_constructor(&mut self, b: &Binding, c: Rc<Ctor>) {
        let list = self.constructors.get_or_insert_with(Vec::new);
        match list.iter_mut().find(|(id, _)| *id == b.id) {
            Some(entry) => entry.1 = c,
            None => list.push((b.id, c)),
        }
    }

    pub fn type_constructor(&self, b: &Binding) -> Option<Rc<Ctor>> {
        self.constructors
            .as_ref()?
            .iter()
            .find(|(id, _)| *id == b.id)
            .map(|(_, c)| c.clone())
    }

    pub fn global_declared_type(&self, info: &Info, b: &Binding) -> R<Option<Ty>> {
        if b.scope != Scope::Global {
            return Err(illegal_arg());
        }
        let Some(g) = &self.globals_declared else {
            return Ok(None);
        };
        self.slot_type(info, &g[b.index])
    }

    fn slot_type(&self, info: &Info, slot: &Slot) -> R<Option<Ty>> {
        match slot {
            Slot::Empty => Ok(None),
            Slot::Ty(t) => Ok(Some(t.clone())),
            Slot::Func(f) => self.function_type(info, *f),
        }
    }

    pub fn binding_type(&self, info: &Info, b: &Binding) -> R<Option<Ty>> {
        self.slot_type(info, &self.binding_types[b.id])
    }

    /// `getType(function)`: no type for the toplevel function.
    pub fn function_type(&self, info: &Info, f: usize) -> R<Option<Ty>> {
        if info.functions[f].is_toplevel {
            return Ok(None);
        }
        match self.annotated_function_type(info, f) {
            Some(t) => Ok(Some(t)),
            None => Ok(Some(info.all_any_function(f)?)),
        }
    }

    pub fn return_type(&self, info: &Info, f: usize) -> Ty {
        if info.functions[f].is_toplevel {
            return any();
        }
        match self.annotated_function_type(info, f) {
            Some(t) => t.return_type(),
            None => any(),
        }
    }

    pub fn get_and_cache_type(&mut self, info: &Info, b: &Binding) -> R<Option<Ty>> {
        match self.binding_types[b.id].clone() {
            Slot::Empty => Ok(None),
            Slot::Ty(t) => Ok(Some(t)),
            Slot::Func(f) => {
                if self.annotated_function_type(info, f).is_some() {
                    return Err(illegal_state());
                }
                let t = self.function_type(info, f)?;
                if let Some(t) = &t {
                    self.binding_types[b.id] = Slot::Ty(t.clone());
                }
                Ok(t)
            }
        }
    }

    pub fn annotated_function_type(&self, info: &Info, f: usize) -> Option<Ty> {
        self.annotated.as_ref()?[info.function_id(f)].clone()
    }

    pub fn uses_type_syntax(&self, info: &Info, f: usize) -> bool {
        self.uses_type_syntax[info.function_id(f)]
    }

    pub fn toplevel_uses_type_syntax(&self) -> bool {
        self.uses_type_syntax.last().copied().unwrap_or(false)
    }

    pub fn set_uses_type_syntax(&mut self, info: &Info, f: usize) {
        self.uses_type_syntax[info.function_id(f)] = true;
    }
}

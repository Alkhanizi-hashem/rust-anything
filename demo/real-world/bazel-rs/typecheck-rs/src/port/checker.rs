//! `TypeChecker`: infers the type of each expression and reports what does not fit the declared types.

use super::ast::*;
use super::labels::label;
use super::lexer::Lexer;
use super::printer::to_string;
use super::resolver::Scope;
use super::spelling::did_you_mean;
use super::table::*;
use super::tagger::{class_name, exc, npe, text};
use super::tmodule::{DumpContext, predeclared_type, universal_type};
use super::types::*;
use std::collections::HashMap;

struct Entry {
    function: usize,
    returns: Vec<usize>,
    fails: Vec<usize>,
}

pub struct Checker<'a> {
    pub info: &'a Info,
    pub lx: &'a mut Lexer,
    pub table: &'a mut TypeTable,
    casts: &'a HashMap<usize, Ty>,
    ctx: DumpContext,
    stack: Vec<Entry>,
}

fn show(e: &Expr) -> String {
    text(&to_string(e))
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn int_value(e: Option<&Expr>) -> Option<i32> {
    match e {
        Some(Expr::Int {
            value: Num::Int(v), ..
        }) => Some(*v),
        _ => None,
    }
}

fn arg_value(a: &Arg) -> &Expr {
    match a {
        Arg::Pos(v) | Arg::Kw(_, v) | Arg::Star(_, v) | Arg::StarStar(_, v) => v,
    }
}

fn arg_name(a: &Arg) -> Option<String> {
    match a {
        Arg::Kw(id, _) => Some(text(&id.name)),
        _ => None,
    }
}

fn to_slice_bound(index: i32, length: i32) -> i32 {
    let index = if index < 0 {
        index.wrapping_add(length)
    } else {
        index
    };
    if index < 0 {
        0
    } else if index > length {
        length
    } else {
        index
    }
}

fn to_reverse_slice_bound(index: i32, length: i32) -> i32 {
    let index = if index < 0 {
        index.wrapping_add(length)
    } else {
        index
    };
    if index < -1 {
        -1
    } else if index >= length {
        length - 1
    } else {
        index
    }
}

impl<'a> Checker<'a> {
    pub fn new(
        info: &'a Info,
        lx: &'a mut Lexer,
        table: &'a mut TypeTable,
        casts: &'a HashMap<usize, Ty>,
    ) -> Checker<'a> {
        Checker {
            info,
            lx,
            table,
            casts,
            ctx: DumpContext,
            stack: Vec::new(),
        }
    }

    fn errorf(&mut self, offset: usize, message: String) {
        self.table.add_error(offset, message);
    }

    fn binary_operator_error(
        &mut self,
        x: &Ty,
        op: &str,
        op_off: usize,
        y: &Ty,
        augmented: bool,
        extra: &str,
    ) {
        let message = format!(
            "operator '{}{}' cannot be applied to types '{}' and '{}'{}",
            label(op),
            if augmented { "=" } else { "" },
            x.repr(),
            y.repr(),
            if extra.is_empty() {
                String::new()
            } else {
                format!(": {extra}")
            }
        );
        self.errorf(op_off, message);
    }

    fn uses_type_syntax(&self) -> bool {
        match self.stack.last() {
            None => true,
            Some(e) => self.table.uses_type_syntax(self.info, e.function),
        }
    }

    fn get_type(&mut self, id: &Ident) -> R<Ty> {
        let binding = self.info.ident_binding[id.uid]
            .map(|b| &self.info.bindings[b])
            .ok_or_else(|| npe("null".into()))?;
        let name = text(&id.name);
        let t = match binding.scope {
            Scope::Universal => Some(universal_type(&name).ok_or_else(|| npe("null".into()))?),
            Scope::Predeclared => Some(predeclared_type(&name).ok_or_else(|| npe("null".into()))?),
            _ => self.table.get_and_cache_type(self.info, binding)?,
        };
        Ok(t.unwrap_or_else(any))
    }

    fn error_if_key_not_int(&mut self, index: &Expr, obj_type: &Ty, key_type: &Ty) -> R<()> {
        let Expr::Index {
            object, lbracket, ..
        } = index
        else {
            return Ok(());
        };
        if !assignable_from(&int(), key_type, &self.ctx)? {
            self.errorf(
                *lbracket,
                format!(
                    "'{}' of type '{}' must be indexed by an integer, but got '{}'",
                    show(object),
                    obj_type.repr(),
                    key_type.repr()
                ),
            );
        }
        Ok(())
    }

    pub fn infer(&mut self, expr: &Expr) -> R<Ty> {
        match expr {
            Expr::Ident(id) => self.get_type(id),
            Expr::Str(_) => Ok(str_()),
            Expr::Int { .. } => Ok(int()),
            Expr::Float { .. } => Ok(float()),
            Expr::Cast { off, value, .. } => {
                self.infer(value)?;
                self.casts
                    .get(off)
                    .cloned()
                    .ok_or_else(|| npe("null".into()))
            }
            Expr::Dot { .. } => self.infer_dot(expr),
            Expr::Index { .. } => self.infer_index(expr),
            Expr::Slice { .. } => self.infer_slice(expr),
            Expr::Lambda { off, body, .. } => {
                let inferred = self.infer(body)?;
                let Some(&f) = self.info.function_of.get(&('l', *off)) else {
                    return Err(npe("null".into()));
                };
                let original = self.table.function_type(self.info, f)?.ok_or_else(|| {
                    npe(format!(
                        "type tagger should have set type for lambda expr '{}'",
                        show(expr)
                    ))
                })?;
                if original.return_type() == inferred {
                    Ok(original)
                } else {
                    let updated = original.with_return_type(inferred)?;
                    self.table.set_annotated_type(self.info, f, updated.clone());
                    Ok(updated)
                }
            }
            Expr::List { tuple, elems, .. } => {
                let mut types = Vec::with_capacity(elems.len());
                for e in elems {
                    types.push(self.infer(e)?);
                }
                Ok(if *tuple {
                    tuple_type(types)
                } else {
                    list_rvalue(union(&types))
                })
            }
            Expr::Dict { entries, .. } => {
                let mut keys = Vec::new();
                let mut values = Vec::new();
                for en in entries {
                    keys.push(self.infer(&en.key)?);
                    values.push(self.infer(&en.value)?);
                }
                Ok(dict_rvalue(union(&keys), union(&values)))
            }
            Expr::Call { .. } => self.infer_call(expr),
            Expr::Cond { then, cond, other } => {
                let c = self.infer(cond)?;
                let t = self.infer(then)?;
                let e = self.infer(other)?;
                if c == never() {
                    Ok(never())
                } else {
                    Ok(union(&[t, e]))
                }
            }
            Expr::Binary {
                x, op, op_off, y, ..
            } => {
                let xt = self.infer(x)?;
                let yt = self.infer(y)?;
                self.infer_binary(x, &xt, op, *op_off, y, &yt, false)
            }
            Expr::Unary { op, off, x } => {
                let xt = self.infer(x)?;
                if xt == never() {
                    return Ok(never());
                } else if *op == "NOT" {
                    return Ok(bool_());
                }
                if xt == any()
                    || ((*op == "MINUS" || *op == "PLUS")
                        && assignable_from(&numeric(), &xt, &self.ctx)?)
                    || (*op == "TILDE" && xt == int())
                {
                    return Ok(xt);
                }
                self.errorf(
                    *off,
                    format!(
                        "operator '{}' cannot be applied to type '{}'",
                        label(op),
                        xt.repr()
                    ),
                );
                Ok(any())
            }
            Expr::Comp { .. } => self.infer_comprehension(expr),
            _ => {
                self.errorf(
                    expr.start(),
                    format!(
                        "UNSUPPORTED: cannot typecheck {} expression",
                        if matches!(expr, Expr::IsInstance { .. }) {
                            "ISINSTANCE"
                        } else {
                            class_name(expr)
                        }
                    ),
                );
                Ok(any())
            }
        }
    }

    fn infer_dot(&mut self, dot: &Expr) -> R<Ty> {
        let Expr::Dot { object, .. } = dot else {
            return Ok(any());
        };
        let obj_type = self.infer(object)?;
        let parts = self.infer_dot_unfolded(dot, &obj_type)?;
        Ok(union(&parts))
    }

    fn infer_dot_unfolded(&mut self, dot: &Expr, obj_type: &Ty) -> R<Vec<Ty>> {
        let Expr::Dot {
            object,
            dot: dot_off,
            field,
        } = dot
        else {
            return Ok(vec![any()]);
        };
        let name = text(&field.name);
        if *obj_type == any() {
            return Ok(vec![any()]);
        }
        let mut result = Vec::new();
        for elem in unfold_union(obj_type) {
            match elem.get_field(&name, &self.ctx) {
                None => {
                    self.errorf(
                        *dot_off,
                        format!(
                            "'{}' of type '{}' does not have field '{name}'",
                            show(object),
                            obj_type.repr()
                        ),
                    );
                    return Ok(vec![any()]);
                }
                Some(t) => result.push(t),
            }
        }
        Ok(result)
    }

    fn infer_index(&mut self, index: &Expr) -> R<Ty> {
        let Expr::Index { object, key, .. } = index else {
            return Ok(any());
        };
        let obj_type = self.infer(object)?;
        let key_type = self.infer(key)?;
        let parts = self.infer_index_unfolded(index, &obj_type, &key_type)?;
        Ok(union(&parts))
    }

    fn infer_index_unfolded(&mut self, index: &Expr, obj_type: &Ty, key_type: &Ty) -> R<Vec<Ty>> {
        let Expr::Index {
            object,
            lbracket,
            key,
            ..
        } = index
        else {
            return Ok(vec![any()]);
        };
        if *obj_type == never() {
            return Ok(vec![never()]);
        } else if *obj_type == any() {
            return Ok(vec![any()]);
        }
        let mut result = Vec::new();
        for elem in unfold_union(obj_type) {
            if elem == any() {
                result.push(any());
            } else if let K::Tuple(element_types) = &*elem.0 {
                self.error_if_key_not_int(index, &elem, key_type)?;
                let mut found = None;
                if let Some(mut i) = int_value(Some(key)) {
                    if i < 0 {
                        i = i.wrapping_add(element_types.len() as i32);
                    }
                    if 0 <= i && (i as usize) < element_types.len() {
                        found = Some(element_types[i as usize].clone());
                    } else {
                        self.errorf(
                            *lbracket,
                            format!(
                                "'{}' of type '{}' is indexed by integer {}, which is out-of-range",
                                show(object),
                                obj_type.repr(),
                                int_value(Some(key)).unwrap_or_default()
                            ),
                        );
                        return Ok(vec![any()]);
                    }
                }
                result.push(match found {
                    Some(t) => t,
                    None => elem.to_homogeneous().element_type(),
                });
            } else if elem.is_abstract_sequence() {
                self.error_if_key_not_int(index, obj_type, key_type)?;
                result.push(elem.element_type());
            } else if elem.is_abstract_mapping() {
                if !assignable_from(&elem.key_type(), key_type, &self.ctx)? {
                    self.errorf(
                        *lbracket,
                        format!(
                            "'{}' of type '{}' requires key type '{}', but got '{}'",
                            show(object),
                            obj_type.repr(),
                            elem.key_type().repr(),
                            key_type.repr()
                        ),
                    );
                }
                result.push(elem.value_type());
            } else if elem == str_() {
                self.error_if_key_not_int(index, obj_type, key_type)?;
                result.push(str_());
            } else {
                self.errorf(
                    *lbracket,
                    format!(
                        "cannot index '{}' of type '{}'",
                        show(object),
                        obj_type.repr()
                    ),
                );
                return Ok(vec![any()]);
            }
        }
        Ok(result)
    }

    fn infer_slice(&mut self, slice: &Expr) -> R<Ty> {
        let Expr::Slice {
            object,
            lbracket,
            start,
            stop,
            step,
            ..
        } = slice
        else {
            return Ok(any());
        };
        let step_expr = step.as_deref();
        let mut step_value = int_value(step_expr);
        match step_value {
            None => {
                step_value = Some(1);
                if let Some(se) = step_expr {
                    let step_type = self.infer(se)?;
                    if !assignable_from(&int(), &step_type, &self.ctx)? {
                        self.errorf(
                            se.start(),
                            format!("got '{}' for slice step, want int", step_type.repr()),
                        );
                        return Ok(any());
                    }
                }
            }
            Some(0) => {
                self.errorf(
                    step_expr.map_or(0, Expr::start),
                    "slice step cannot be zero".into(),
                );
                return Ok(any());
            }
            _ => {}
        }
        if let Some(e) = start {
            let t = self.infer(e)?;
            if !assignable_from(&int(), &t, &self.ctx)? {
                self.errorf(
                    e.start(),
                    format!("got '{}' for start index, want int", t.repr()),
                );
                return Ok(any());
            }
        }
        if let Some(e) = stop {
            let t = self.infer(e)?;
            if !assignable_from(&int(), &t, &self.ctx)? {
                self.errorf(
                    e.start(),
                    format!("got '{}' for stop index, want int", t.repr()),
                );
                return Ok(any());
            }
        }
        let obj_type = self.infer(object)?;
        if obj_type == never() {
            return Ok(never());
        } else if obj_type == any() {
            return Ok(any());
        }
        let step_value = step_value.unwrap_or(1);
        let mut results = Vec::new();
        for elem in unfold_union(&obj_type) {
            if elem == any() {
                results.push(any());
            } else if elem == str_() {
                results.push(str_());
            } else if let K::Tuple(types) = &*elem.0 {
                let len = types.len() as i32;
                let start_v = int_value(start.as_deref());
                let stop_v = int_value(stop.as_deref());
                let exact = |e: Option<&Expr>, v: Option<i32>| e.is_none() || v.is_some();
                if exact(start.as_deref(), start_v) && exact(stop.as_deref(), stop_v) {
                    let mut out = Vec::new();
                    if step_value > 0 {
                        let start_c = start_v.map_or(0, |s| to_slice_bound(s, len));
                        let stop_c = stop_v.map_or(len, |s| to_slice_bound(s, len));
                        let mut i = start_c as i64;
                        while i < stop_c as i64 && i == (i as i32) as i64 {
                            out.push(types[i as usize].clone());
                            i += step_value as i64;
                        }
                    } else {
                        let start_c = start_v.map_or(len - 1, |s| to_reverse_slice_bound(s, len));
                        let stop_c = stop_v.map_or(-1, |s| to_reverse_slice_bound(s, len));
                        let mut i = start_c as i64;
                        while i > stop_c as i64 && i == (i as i32) as i64 {
                            out.push(types[i as usize].clone());
                            i += step_value as i64;
                        }
                    }
                    results.push(tuple_type(out));
                } else {
                    results.push(elem.to_homogeneous());
                }
            } else if elem.is_abstract_sequence() {
                results.push(elem.clone());
            } else {
                self.errorf(
                    *lbracket,
                    format!(
                        "invalid slice operand '{}' of type '{}', expected Sequence or str",
                        show(object),
                        elem.repr()
                    ),
                );
                results.push(any());
            }
        }
        Ok(union(&results))
    }

    #[allow(clippy::too_many_arguments)]
    fn infer_binary(
        &mut self,
        x_expr: &Expr,
        x: &Ty,
        op: &str,
        op_off: usize,
        y_expr: &Expr,
        y: &Ty,
        augmented: bool,
    ) -> R<Ty> {
        let is_never = *x == never() || *y == never();
        match op {
            "EQUALS_EQUALS" | "NOT_EQUALS" => Ok(if is_never { never() } else { bool_() }),
            "AND" | "OR" => Ok(if *x == never() {
                never()
            } else {
                union(&[x.clone(), y.clone()])
            }),
            "LESS" | "LESS_EQUALS" | "GREATER" | "GREATER_EQUALS" => {
                if comparable(x, y, &self.ctx)? {
                    return Ok(if is_never { never() } else { bool_() });
                }
                self.binary_operator_error(x, op, op_off, y, augmented, "");
                Ok(any())
            }
            _ => {
                if is_never {
                    return Ok(never());
                }
                let xs = unfold_union(x);
                let ys = unfold_union(y);
                let mut results = Vec::new();
                for xe in &xs {
                    for ye in &ys {
                        let mut result = infer_binary_operator(xe, op, ye);
                        if result.is_none() && op == "STAR" {
                            if assignable_from(&int(), xe, &self.ctx)? && ye.is_tuple_type() {
                                result = Some(infer_tuple_repetition(ye, x_expr));
                            } else if assignable_from(&int(), ye, &self.ctx)? && xe.is_tuple_type()
                            {
                                result = Some(infer_tuple_repetition(xe, y_expr));
                            }
                        }
                        match result {
                            None => {
                                self.binary_operator_error(x, op, op_off, y, augmented, "");
                                return Ok(any());
                            }
                            Some(r) => results.push(r),
                        }
                    }
                }
                Ok(union(&results))
            }
        }
    }

    fn infer_call(&mut self, call: &Expr) -> R<Ty> {
        let Expr::Call {
            function,
            lparen,
            args,
            ..
        } = call
        else {
            return Ok(any());
        };
        let mut varargs: Option<(&Expr, Ty)> = None;
        let mut kwargs: Option<(&Expr, Ty)> = None;
        let mut num_args = args.len();
        if num_args > 0
            && let Arg::StarStar(_, value) = &args[num_args - 1]
        {
            let t = self.infer(value)?;
            match kwargs_value_type(&t, &self.ctx)? {
                None => {
                    self.errorf(
                        value.start(),
                        format!(
                            "argument after ** must be a dict with string keys, not '{}'",
                            t.repr()
                        ),
                    );
                    return Ok(any());
                }
                Some(v) => kwargs = Some((value, v)),
            }
            num_args -= 1;
        }
        if num_args > 0
            && let Arg::Star(_, value) = &args[num_args - 1]
        {
            let t = self.infer(value)?;
            match varargs_element_type(&t) {
                None => {
                    self.errorf(
                        value.start(),
                        format!("argument after * must be a sequence, not '{}'", t.repr()),
                    );
                    return Ok(any());
                }
                Some(v) => varargs = Some((value, v)),
            }
            num_args -= 1;
        }
        let call_type = self.infer(function)?;
        if call_type == never() {
            return Ok(never());
        }
        if call_type == any() || call_type == any_callable() {
            return Ok(any());
        }
        let mut arg_types = Vec::with_capacity(num_args);
        for a in &args[..num_args] {
            arg_types.push(self.infer(arg_value(a))?);
        }
        let num_positional = args.iter().filter(|a| matches!(a, Arg::Pos(_))).count();
        let mut returns = Vec::new();
        for elem in unfold_union(&call_type) {
            if elem == any() {
                returns.push(any());
                continue;
            }
            let Some(callable) = to_callable_type(&elem, &self.ctx) else {
                self.errorf(
                    function.start(),
                    format!(
                        "'{}' is not callable; got type '{}'",
                        show(function),
                        call_type.repr()
                    ),
                );
                return Ok(any());
            };
            let names = callable.param_names();
            let mut residual_positional: Vec<usize> = Vec::new();
            let mut residual_named: Vec<usize> = Vec::new();
            let mut seen_mandatory: Vec<String> = Vec::new();
            for i in 0..num_args {
                let arg = &args[i];
                let parameter_index: i64;
                if i < num_positional {
                    if i < callable.num_positional() {
                        parameter_index = i as i64;
                    } else {
                        residual_positional.push(i);
                        continue;
                    }
                } else {
                    parameter_index = match arg_name(arg) {
                        Some(n) => names.iter().position(|x| *x == n).map_or(-1, |p| p as i64),
                        None => -1,
                    };
                    if parameter_index < callable.num_positional_only() as i64 {
                        residual_named.push(i);
                        continue;
                    }
                }
                let parameter_name = names[parameter_index as usize].clone();
                let parameter_type = callable.param_type(parameter_index)?;
                if callable.is_mandatory(parameter_index)? {
                    seen_mandatory.push(parameter_name.clone());
                }
                if !assignable_from(&parameter_type, &arg_types[i], &self.ctx)? {
                    let description = if matches!(&*callable.0, K::Simple { .. }) {
                        format!("#{}", parameter_index + 1)
                    } else {
                        format!("'{parameter_name}'")
                    };
                    self.errorf(
                        arg.start(),
                        format!(
                            "in call to '{}()', parameter {description} got value of type '{}', want '{}'",
                            show(function),
                            arg_types[i].repr(),
                            parameter_type.repr()
                        ),
                    );
                    return Ok(any());
                }
            }
            if !self.check_residual_positionals(
                &residual_positional,
                call,
                &callable,
                &arg_types,
                num_positional,
            )? || !self.check_residual_named(&residual_named, call, &callable, &arg_types)?
            {
                return Ok(any());
            }
            if !self.check_missing_mandatory(
                &seen_mandatory,
                varargs.is_some(),
                kwargs.is_some(),
                call,
                *lparen,
                &callable,
                num_positional,
            )? {
                return Ok(any());
            }
            if let Some((expr, element)) = &varargs
                && !self.check_assignable(
                    callable.varargs_type(),
                    Some(element.clone()),
                    function,
                    expr.start(),
                    "elements of argument after *",
                )?
            {
                return Ok(any());
            }
            if let Some((expr, value)) = &kwargs
                && !self.check_assignable(
                    callable.kwargs_type(),
                    Some(value.clone()),
                    function,
                    expr.start(),
                    "values of argument after **",
                )?
            {
                return Ok(any());
            }
            returns.push(callable.return_type());
        }
        Ok(union(&returns))
    }

    fn check_assignable(
        &mut self,
        lhs: Option<Ty>,
        rhs: Option<Ty>,
        function: &Expr,
        offset: usize,
        description: &str,
    ) -> R<bool> {
        if let (Some(l), Some(r)) = (lhs, rhs)
            && !assignable_from(&l, &r, &self.ctx)?
        {
            self.errorf(
                offset,
                format!(
                    "in call to '{}()', {description} must be '{}', not '{}'",
                    show(function),
                    l.repr(),
                    r.repr()
                ),
            );
            return Ok(false);
        }
        Ok(true)
    }

    fn check_residual_positionals(
        &mut self,
        residual: &[usize],
        call: &Expr,
        callable: &Ty,
        arg_types: &[Ty],
        num_positional: usize,
    ) -> R<bool> {
        let Expr::Call { function, args, .. } = call else {
            return Ok(true);
        };
        if residual.is_empty() {
            return Ok(true);
        }
        let Some(varargs) = callable.varargs_type() else {
            let index = callable.num_positional();
            let offset = args
                .get(index)
                .ok_or_else(|| {
                    exc(
                        "IndexOutOfBoundsException",
                        format!("index ({index}) must be less than size ({})", args.len()),
                    )
                })?
                .start();
            self.errorf(
                offset,
                format!(
                    "'{}()' {} but got {}",
                    show(function),
                    describe_accepts_positionals(callable)?,
                    num_positional
                ),
            );
            return Ok(false);
        };
        for &i in residual {
            if !self.check_assignable(
                Some(varargs.clone()),
                Some(arg_types[i].clone()),
                function,
                args[i].start(),
                "residual positional arguments",
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn check_residual_named(
        &mut self,
        residual: &[usize],
        call: &Expr,
        callable: &Ty,
        arg_types: &[Ty],
    ) -> R<bool> {
        let Expr::Call { function, args, .. } = call else {
            return Ok(true);
        };
        if residual.is_empty() {
            return Ok(true);
        }
        let Some(kwargs) = callable.kwargs_type() else {
            let named: Vec<&Arg> = residual.iter().map(|&i| &args[i]).collect();
            let names: Vec<String> = named
                .iter()
                .map(|a| arg_name(a).unwrap_or_else(|| "null".into()))
                .collect();
            let suggestion = if named.len() == 1 {
                match arg_name(named[0]) {
                    Some(n) => did_you_mean(
                        n,
                        callable.param_names()[callable.num_positional_only()..].to_vec(),
                    )
                    .unwrap_or_default(),
                    None => String::new(),
                }
            } else {
                String::new()
            };
            self.errorf(
                named[0].start(),
                format!(
                    "'{}()' got unexpected keyword argument{}: {}{}",
                    show(function),
                    plural(named.len()),
                    names.join(", "),
                    suggestion
                ),
            );
            return Ok(false);
        };
        for &i in residual {
            if !self.check_assignable(
                Some(kwargs.clone()),
                Some(arg_types[i].clone()),
                function,
                args[i].start(),
                "residual keyword arguments",
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_missing_mandatory(
        &mut self,
        seen: &[String],
        has_varargs: bool,
        has_kwargs: bool,
        call: &Expr,
        lparen: usize,
        callable: &Ty,
        num_positional: usize,
    ) -> R<bool> {
        let Expr::Call { function, .. } = call else {
            return Ok(true);
        };
        if seen.len() < callable.num_mandatory() {
            let names = callable.param_names();
            let mut missing: Vec<String> = Vec::new();
            for (i, name) in names.iter().enumerate() {
                if !callable.is_mandatory(i as i64)? {
                    continue;
                }
                if !seen.contains(name) {
                    let positional_only = i < callable.num_positional_only() && !has_varargs;
                    let positional = i < callable.num_positional() && !has_varargs && !has_kwargs;
                    let keyword_only = i >= callable.num_positional() && !has_kwargs;
                    if positional_only || positional || keyword_only {
                        missing.push(name.clone());
                    }
                }
            }
            if !missing.is_empty() {
                if matches!(&*callable.0, K::Simple { .. }) {
                    self.errorf(
                        lparen,
                        format!(
                            "'{}()' {} but got {}",
                            show(function),
                            describe_accepts_positionals(callable)?,
                            num_positional
                        ),
                    );
                } else {
                    self.errorf(
                        lparen,
                        format!(
                            "'{}()' missing {} required argument{}: {}",
                            show(function),
                            missing.len(),
                            plural(missing.len()),
                            missing.join(", ")
                        ),
                    );
                }
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn infer_comprehension(&mut self, comp: &Expr) -> R<Ty> {
        let Expr::Comp {
            is_dict,
            body,
            clauses,
            ..
        } = comp
        else {
            return Ok(any());
        };
        for clause in clauses {
            match clause {
                Clause::For { vars, seq, .. } => {
                    self.check_for_clause(vars, seq, "comprehension 'for' clause")?;
                }
                Clause::If { cond, .. } => {
                    self.infer(cond)?;
                }
            }
        }
        match &**body {
            CompBody::Entry(en) if *is_dict => {
                let k = self.infer(&en.key)?;
                let v = self.infer(&en.value)?;
                Ok(dict(k, v))
            }
            CompBody::Expr(e) if !*is_dict => Ok(list(self.infer(e)?)),
            _ => Err(exc(
                "ClassCastException",
                "comprehension body of the wrong kind".into(),
            )),
        }
    }

    fn check_for_clause(&mut self, vars: &Expr, iterable: &Expr, what: &str) -> R<()> {
        let iterable_type = self.infer(iterable)?;
        let vars_rhs = if iterable_type == never() {
            never()
        } else if iterable_type == any() {
            any()
        } else {
            let mut elements = Vec::new();
            for elem in unfold_union(&iterable_type) {
                if elem == any() {
                    elements.push(any());
                } else if elem.is_abstract_collection() {
                    elements.push(elem.element_type());
                } else {
                    self.errorf(
                        iterable.start(),
                        format!(
                            "{what} operand must be an iterable, got '{}'",
                            iterable_type.repr()
                        ),
                    );
                }
            }
            union(&elements)
        };
        self.assign(vars, &vars_rhs)
    }

    // ---- assignment --------------------------------------------------------------------------------

    fn assign(&mut self, lhs: &Expr, rhs: &Ty) -> R<()> {
        if !self.uses_type_syntax() {
            return Err(illegal_state());
        }
        if let Expr::List { elems, .. } = lhs {
            return self.assign_sequence(lhs, elems, rhs);
        }
        let meet = self.infer_individual_target(lhs)?;
        for lhs_type in &meet {
            if !assignable_from(lhs_type, rhs, &self.ctx)? {
                self.errorf(
                    lhs.start(),
                    format!(
                        "cannot assign type '{}' to {}",
                        rhs.repr(),
                        format_with_meet(lhs, &meet)
                    ),
                );
                break;
            }
        }
        if let Expr::Ident(id) = lhs {
            let binding = self.info.ident_binding[id.uid]
                .map(|b| &self.info.bindings[b])
                .ok_or_else(|| npe("null".into()))?;
            if self.table.get_and_cache_type(self.info, binding)?.is_none() {
                self.table.set_inferred_type(binding, rhs.to_lvalue());
            }
        }
        Ok(())
    }

    fn infer_individual_target(&mut self, lhs: &Expr) -> R<Vec<Ty>> {
        match lhs {
            Expr::Index { object, key, .. } => {
                let object_type = self.infer(object)?;
                let key_type = self.infer(key)?;
                if !object_type.has_set_index() {
                    self.errorf(
                        lhs.start(),
                        format!(
                            "{} of type '{}' does not support item assignment",
                            show(object),
                            object_type.repr()
                        ),
                    );
                }
                self.infer_index_unfolded(lhs, &object_type, &key_type)
            }
            Expr::Dot { object, .. } => {
                let object_type = self.infer(object)?;
                if !object_type.has_set_field() {
                    self.errorf(
                        lhs.start(),
                        format!(
                            "{} of type '{}' does not support field assignment",
                            show(object),
                            object_type.repr()
                        ),
                    );
                }
                self.infer_dot_unfolded(lhs, &object_type)
            }
            Expr::Ident(_) => Ok(vec![self.infer(lhs)?]),
            _ => {
                let t = self.infer(lhs)?;
                self.errorf(
                    lhs.start(),
                    format!(
                        "{} of type '{}' is not a valid target for assignment",
                        show(lhs),
                        t.repr()
                    ),
                );
                Ok(vec![any()])
            }
        }
    }

    fn assign_sequence(&mut self, lhs: &Expr, elems: &[Expr], rhs: &Ty) -> R<()> {
        if *rhs == any() {
            for e in elems {
                self.assign(e, &any())?;
            }
            return Ok(());
        }
        let parts = unfold_union(rhs);
        for part in &parts {
            if let K::Tuple(types) = &*part.0 {
                if elems.len() != types.len() {
                    self.errorf(
                        lhs.start(),
                        format!(
                            "cannot assign type '{}' to '{}'; want {}-element sequence",
                            rhs.repr(),
                            show(lhs),
                            elems.len()
                        ),
                    );
                    return Ok(());
                }
            } else if !is_collection(rhs, &self.ctx)? {
                self.errorf(
                    lhs.start(),
                    format!(
                        "cannot assign non-iterable type '{}' to '{}'",
                        rhs.repr(),
                        show(lhs)
                    ),
                );
                return Ok(());
            }
        }
        for (i, element) in elems.iter().enumerate() {
            let mut types = Vec::with_capacity(parts.len());
            for part in &parts {
                if let K::Tuple(ts) = &*part.0 {
                    types.push(ts[i].clone());
                } else if part.is_abstract_collection() {
                    types.push(part.element_type());
                } else if *part == any() {
                    types.push(any());
                }
            }
            self.assign(element, &union(&types))?;
        }
        Ok(())
    }

    // ---- statements ---------------------------------------------------------------------------------

    fn visit_block(&mut self, stmts: &[Stmt]) -> R<()> {
        for s in stmts {
            self.visit_stmt(s)?;
        }
        Ok(())
    }

    fn visit_stmt(&mut self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Assign {
                lhs,
                op,
                op_off,
                rhs,
                ..
            } => {
                if !self.uses_type_syntax() {
                    return Ok(());
                }
                if let Some(op) = op {
                    let meet = self.infer_individual_target(lhs)?;
                    let rhs_type = self.infer(rhs)?;
                    for lhs_type in &meet {
                        let result =
                            self.infer_binary(lhs, lhs_type, op, *op_off, rhs, &rhs_type, true)?;
                        if !assignable_from(lhs_type, &result, &self.ctx)? {
                            let extra = format!(
                                "cannot update {} with a result value of type '{}'",
                                format_with_meet(lhs, &meet),
                                result.repr()
                            );
                            self.binary_operator_error(
                                lhs_type, op, *op_off, &rhs_type, true, &extra,
                            );
                        }
                    }
                } else {
                    let rhs_type = self.infer(rhs)?;
                    self.assign(lhs, &rhs_type)?;
                }
            }
            Stmt::For {
                vars,
                collection,
                body,
                ..
            } => {
                if self.uses_type_syntax() {
                    self.check_for_clause(vars, collection, "'for' loop")?;
                }
                self.visit_block(body)?;
            }
            Stmt::Def {
                off,
                id,
                params,
                body,
                ..
            } => self.visit_def(*off, id, params, body)?,
            Stmt::If {
                cond, then, other, ..
            } => {
                if self.uses_type_syntax() {
                    self.infer(cond)?;
                }
                self.visit_block(then)?;
                if let Some(o) = other {
                    self.visit_block(o)?;
                }
            }
            Stmt::Expr(e) => {
                if !self.uses_type_syntax() {
                    return Ok(());
                }
                let t = self.infer(e)?;
                if t == never()
                    && let Some(entry) = self.stack.last_mut()
                {
                    entry.fails.push(s.start());
                }
            }
            Stmt::Return { result, off } => {
                if !self.uses_type_syntax() {
                    return Ok(());
                }
                let return_type = match result {
                    None => none(),
                    Some(r) => self.infer(r)?,
                };
                let Some(entry) = self.stack.last() else {
                    return Err(illegal_state());
                };
                let function = entry.function;
                let expected = self.table.return_type(self.info, function);
                if !assignable_from(&expected, &return_type, &self.ctx)? {
                    let Some(r) = result else {
                        return Err(npe(
                            "Cannot invoke \"net.starlark.java.syntax.Expression.getStartLocation()\" because the return value of \"net.starlark.java.syntax.ReturnStatement.getResult()\" is null".into(),
                        ));
                    };
                    self.errorf(
                        r.start(),
                        format!(
                            "{}() declares return type '{}' but may return '{}'",
                            text(&self.info.functions[function].name),
                            expected.repr(),
                            return_type.repr()
                        ),
                    );
                }
                if let Some(entry) = self.stack.last_mut() {
                    entry.returns.push(*off);
                }
            }
            Stmt::Flow { .. } | Stmt::Load { .. } | Stmt::TypeAlias { .. } | Stmt::Var { .. } => {}
        }
        Ok(())
    }

    fn visit_def(&mut self, off: usize, id: &Ident, params: &[Param], body: &[Stmt]) -> R<()> {
        let Some(&function) = self.info.function_of.get(&('d', off)) else {
            return Err(npe("null".into()));
        };
        self.stack.push(Entry {
            function,
            returns: Vec::new(),
            fails: Vec::new(),
        });
        let mut callable: Option<Ty> = None;
        if self.table.uses_type_syntax(self.info, function) {
            let c = self
                .table
                .function_type(self.info, function)?
                .ok_or_else(|| {
                    npe(format!(
                        "type tagger should have set type for def statement '{}'",
                        text(&id.name)
                    ))
                })?;
            let num_non_special = c.num_non_residual();
            let mut i_param = 0;
            for i_type in 0..num_non_special {
                while !matches!(
                    params.get(i_param),
                    Some(Param::Mand { .. } | Param::Opt { .. })
                ) {
                    i_param += 1;
                    if i_param >= params.len() {
                        return Err(exc(
                            "IndexOutOfBoundsException",
                            format!("Index {i_param} out of bounds for length {}", params.len()),
                        ));
                    }
                }
                if let Param::Opt {
                    id: pid, default, ..
                } = &params[i_param]
                {
                    let default_type = self.infer(default)?;
                    let param_type = c.param_type(i_type as i64)?;
                    if !assignable_from(&param_type, &default_type, &self.ctx)? {
                        self.errorf(
                            default.start(),
                            format!(
                                "{}(): parameter '{}' has default value of type '{}', declares '{}'",
                                text(&id.name),
                                text(&pid.name),
                                default_type.repr(),
                                param_type.repr()
                            ),
                        );
                    }
                }
                i_param += 1;
            }
            callable = Some(c);
        }
        self.visit_block(body)?;
        let Some(entry) = self.stack.pop() else {
            return Err(illegal_state());
        };
        if entry.function != function {
            return Err(illegal_state());
        }
        if let Some(c) = callable {
            let implicit = implicit_none_return(body, &entry.returns, &entry.fails);
            if let Some(stmt_start) = implicit
                && !assignable_from(&c.return_type(), &none(), &self.ctx)?
            {
                self.errorf(
                    stmt_start,
                    format!(
                        "{}() declares return type '{}' but may return 'None' implicitly by returning to the caller without executing a 'return' statement",
                        text(&id.name),
                        c.return_type().repr()
                    ),
                );
            }
        }
        Ok(())
    }

    /// `checkFile` and `checkProgram`.
    pub fn check_file(&mut self, stmts: &[Stmt]) -> R<()> {
        if !self.stack.is_empty() {
            return Err(illegal_state());
        }
        let top = self.info.toplevel();
        self.stack.push(Entry {
            function: top,
            returns: Vec::new(),
            fails: Vec::new(),
        });
        self.visit_block(stmts)?;
        match self.stack.pop() {
            Some(e) if e.function == top => Ok(()),
            _ => Err(illegal_state()),
        }
    }
}

fn tuple_type(types: Vec<Ty>) -> Ty {
    tuple(types)
}

fn infer_tuple_repetition(t: &Ty, times_expr: &Expr) -> Ty {
    match int_value(Some(times_expr)) {
        Some(times) => t.repeat(times as i64),
        None => t.to_homogeneous(),
    }
}

fn format_with_meet(expr: &Expr, types: &[Ty]) -> String {
    if types.len() == 1 {
        format!("'{}' of type '{}'", show(expr), types[0].repr())
    } else {
        format!(
            "'{}' which expects a value satisfying all of the {} types [{}]",
            show(expr),
            types.len(),
            types
                .iter()
                .map(|t| format!("'{}'", t.repr()))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn varargs_element_type(maybe_sequence: &Ty) -> Option<Ty> {
    if *maybe_sequence == any() {
        return Some(any());
    }
    let mut elements = Vec::new();
    for u in unfold_union(maybe_sequence) {
        if u.is_abstract_sequence() {
            elements.push(u.element_type());
        } else {
            return None;
        }
    }
    Some(union(&elements))
}

fn kwargs_value_type(maybe_mapping: &Ty, ctx: &dyn Context) -> R<Option<Ty>> {
    if *maybe_mapping == any() {
        return Ok(Some(any()));
    }
    let mut values = Vec::new();
    for u in unfold_union(maybe_mapping) {
        if u.is_abstract_mapping() && assignable_from(&str_(), &u.key_type(), ctx)? {
            values.push(u.value_type());
        } else {
            return Ok(None);
        }
    }
    Ok(Some(union(&values)))
}

fn describe_accepts_positionals(callable: &Ty) -> R<String> {
    if callable.varargs_type().is_some() {
        Ok(format!(
            "accepts {} or more positional argument{}",
            callable.num_positional(),
            plural(callable.num_positional())
        ))
    } else if callable.num_positional() == 0 {
        Ok("does not accept positional arguments".into())
    } else {
        let mut all_mandatory = true;
        for i in 0..callable.num_positional() {
            if !callable.is_mandatory(i as i64)? {
                all_mandatory = false;
                break;
            }
        }
        Ok(format!(
            "accepts {} {} positional argument{}",
            if all_mandatory {
                "exactly"
            } else {
                "no more than"
            },
            callable.num_positional(),
            plural(callable.num_positional())
        ))
    }
}

/// `getImplicitNoneReturn`: the offset of the statement that may fall off the end of a function.
fn implicit_none_return(body: &[Stmt], returns: &[usize], fails: &[usize]) -> Option<usize> {
    let last = body.last()?;
    if returns.contains(&last.start()) || fails.contains(&last.start()) {
        return None;
    }
    if let Stmt::If { then, other, .. } = last {
        let Some(other) = other else {
            return Some(last.start());
        };
        return implicit_none_return(then, returns, fails)
            .or_else(|| implicit_none_return(other, returns, fails));
    }
    Some(last.start())
}

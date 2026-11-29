//! `lib/size.js`: `AST_Node.prototype.size` and the `_size` of every node class, an estimate of
//! the number of characters the node prints as.
//!
//! `size.js` is built on three things from other modules. Until their Rust versions are final,
//! this module carries private copies that follow the JavaScript they stand for line by line:
//!
//! * `walk_parent` and the `_children_backwards` of every class (`ast.js`), see
//!   [`walk_parent`] / [`children_backwards`]. A tree-walker module that offers both can replace
//!   them: what `size` needs is `walk_parent(node, cb, initial_stack)` with `cb(node, info)`
//!   returning "do not descend", and `info.parent(n)` (`-1` is the current node).
//! * `first_in_statement(info)` (`utils/first_in_statement.js`), [`first_in_statement`].
//! * `needs_parens` of `AST_Binary` and its subclasses (`output.js`), [`needs_parens_binary`].
//!   `size.js` only calls it on `Binary`, `Assign` and `DefaultAssign`.
//!
//! What it reads from the compressor is the [`SizeCompressor`] trait: `compressor._mangle_options`,
//! `compressor.stack`, and `thedef.unmangleable(mangle_options)` (the scope module's `SymbolDef`).
//!
//! Sizes are `f64`, as in JavaScript: `AST_Number._size` of `1e999` (`Infinity`) is `Infinity`.
//! Where the JavaScript would throw (`export default {}` reaches `first_in_statement(undefined)`,
//! because `AST_Export._size` calls `exported_value._size()` without `info`), a function returns
//! `Err` with the message V8 gives.
use crate::js;
use crate::jsnum::number_to_string;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::val::Val;

/// What `size` reads from the compressor (`size(compressor, stack)`).
pub trait SizeCompressor {
    /// `compressor._mangle_options` is set (an object, so truthy).
    fn has_mangle_options(&self) -> bool;
    /// `compressor.stack`: the ancestors being walked by the compressor, outermost first.
    fn stack(&self) -> Vec<Node>;
    /// `thedef.unmangleable(compressor._mangle_options)` for a symbol's `thedef` (a truthy value
    /// of the scope module's `SymbolDef`).
    fn unmangleable(&self, thedef: &Val) -> bool;
}

/// The message V8 gives for `undefined.parent(...)`: `_size` of a node that needs the walk info,
/// called without it.
const NO_INFO: &str = "Cannot read properties of undefined (reading 'parent')";

/// `info` of `walk_parent`: `info.parent(n)`.
pub struct WalkInfo<'a> {
    /// `stack`: the initial stack followed by the nodes being walked through.
    stack: Vec<Node>,
    /// `initial_stack`, when the caller gave one (an empty one counts, as in JavaScript).
    initial: Option<&'a [Node]>,
    /// `current`.
    current: Node,
}

impl WalkInfo<'_> {
    /// `info.parent(n)`. `-1` is the node being visited; `0` its parent.
    pub fn parent(&self, n: isize) -> Option<Node> {
        if n == -1 {
            return Some(self.current.clone());
        }
        let mut n = n;
        // [ p1 p0 ] [ 1 0 ]
        if let Some(initial) = self.initial
            && n >= self.stack.len() as isize
        {
            n -= self.stack.len() as isize;
            let i = initial.len() as isize - (n + 1);
            return if i >= 0 {
                initial.get(i as usize).cloned()
            } else {
                None
            };
        }
        let i = self.stack.len() as isize - (1 + n);
        if i >= 0 {
            self.stack.get(i as usize).cloned()
        } else {
            None
        }
    }
}

/// `_children_backwards(push)` of the node's class: the nodes it pushes, in push order.
pub fn children_backwards(node: &Node) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    // `push(this.x)` of a property that is always there.
    fn push_prop(out: &mut Vec<Node>, node: &Node, p: Prop) {
        if let Some(n) = node.node(p) {
            out.push(n);
        }
    }
    // `if (this.x) push(this.x)`; a node is always truthy.
    fn push_opt(out: &mut Vec<Node>, node: &Node, p: Prop) {
        push_prop(out, node, p);
    }
    // `let i = this.x.length; while (i--) push(this.x[i]);`
    fn push_rev(out: &mut Vec<Node>, node: &Node, p: Prop) {
        for n in node.nodes(p).into_iter().rev() {
            out.push(n);
        }
    }
    for k in node.kind().chain() {
        match k {
            Kind::SimpleStatement => push_prop(&mut out, node, Prop::body),
            Kind::Block => push_rev(&mut out, node, Prop::body),
            Kind::LabeledStatement => {
                push_prop(&mut out, node, Prop::body);
                push_prop(&mut out, node, Prop::label);
            }
            Kind::Do => {
                push_prop(&mut out, node, Prop::condition);
                push_prop(&mut out, node, Prop::body);
            }
            Kind::While => {
                push_prop(&mut out, node, Prop::body);
                push_prop(&mut out, node, Prop::condition);
            }
            Kind::For => {
                push_prop(&mut out, node, Prop::body);
                push_opt(&mut out, node, Prop::step);
                push_opt(&mut out, node, Prop::condition);
                push_opt(&mut out, node, Prop::init);
            }
            Kind::ForIn => {
                push_prop(&mut out, node, Prop::body);
                push_opt(&mut out, node, Prop::object);
                push_opt(&mut out, node, Prop::init);
            }
            Kind::With => {
                push_prop(&mut out, node, Prop::body);
                push_prop(&mut out, node, Prop::expression);
            }
            Kind::Expansion => push_prop(&mut out, node, Prop::expression),
            Kind::Lambda => {
                push_rev(&mut out, node, Prop::body);
                push_rev(&mut out, node, Prop::argnames);
                push_opt(&mut out, node, Prop::name);
            }
            Kind::Destructuring => push_rev(&mut out, node, Prop::names),
            Kind::PrefixedTemplateString => {
                push_prop(&mut out, node, Prop::template_string);
                push_prop(&mut out, node, Prop::prefix);
            }
            Kind::TemplateString => push_rev(&mut out, node, Prop::segments),
            Kind::Exit => push_opt(&mut out, node, Prop::value),
            Kind::LoopControl => push_opt(&mut out, node, Prop::label),
            Kind::Await => push_prop(&mut out, node, Prop::expression),
            Kind::Yield => push_opt(&mut out, node, Prop::expression),
            Kind::If => {
                push_opt(&mut out, node, Prop::alternative);
                push_prop(&mut out, node, Prop::body);
                push_prop(&mut out, node, Prop::condition);
            }
            Kind::Switch | Kind::Case => {
                push_rev(&mut out, node, Prop::body);
                push_prop(&mut out, node, Prop::expression);
            }
            Kind::Try => {
                push_opt(&mut out, node, Prop::bfinally);
                push_opt(&mut out, node, Prop::bcatch);
                push_prop(&mut out, node, Prop::body);
            }
            Kind::Catch => {
                push_rev(&mut out, node, Prop::body);
                push_opt(&mut out, node, Prop::argname);
            }
            Kind::DefinitionsLike => push_rev(&mut out, node, Prop::definitions),
            Kind::VarDefLike => {
                push_opt(&mut out, node, Prop::value);
                push_prop(&mut out, node, Prop::name);
            }
            Kind::NameMapping => {
                push_prop(&mut out, node, Prop::name);
                push_prop(&mut out, node, Prop::foreign_name);
            }
            Kind::Import => {
                push_prop(&mut out, node, Prop::module_name);
                push_rev(&mut out, node, Prop::imported_names);
                push_opt(&mut out, node, Prop::imported_name);
            }
            Kind::DynamicImport => push_rev(&mut out, node, Prop::args),
            Kind::Export => {
                push_opt(&mut out, node, Prop::module_name);
                push_rev(&mut out, node, Prop::exported_names);
                push_opt(&mut out, node, Prop::exported_value);
                push_opt(&mut out, node, Prop::exported_definition);
            }
            Kind::Call => {
                push_rev(&mut out, node, Prop::args);
                push_prop(&mut out, node, Prop::expression);
            }
            Kind::Sequence => push_rev(&mut out, node, Prop::expressions),
            Kind::Dot | Kind::DotHash | Kind::Chain | Kind::Unary => {
                push_prop(&mut out, node, Prop::expression)
            }
            Kind::Sub => {
                push_prop(&mut out, node, Prop::property);
                push_prop(&mut out, node, Prop::expression);
            }
            Kind::Binary => {
                push_prop(&mut out, node, Prop::right);
                push_prop(&mut out, node, Prop::left);
            }
            Kind::Conditional => {
                push_prop(&mut out, node, Prop::alternative);
                push_prop(&mut out, node, Prop::consequent);
                push_prop(&mut out, node, Prop::condition);
            }
            Kind::Array => push_rev(&mut out, node, Prop::elements),
            Kind::Object => push_rev(&mut out, node, Prop::properties),
            Kind::ObjectProperty => {
                push_prop(&mut out, node, Prop::value);
                // `if (this.key instanceof AST_Node)`
                push_prop(&mut out, node, Prop::key);
            }
            Kind::Class => {
                push_rev(&mut out, node, Prop::properties);
                push_opt(&mut out, node, Prop::extends_);
                push_opt(&mut out, node, Prop::name);
            }
            Kind::ClassProperty => {
                push_prop(&mut out, node, Prop::value);
                push_prop(&mut out, node, Prop::key);
            }
            Kind::ClassPrivateProperty => push_prop(&mut out, node, Prop::value),
            Kind::PrivateIn => {
                push_prop(&mut out, node, Prop::value);
                push_prop(&mut out, node, Prop::key);
            }
            Kind::ClassStaticBlock => push_rev(&mut out, node, Prop::body),
            Kind::Node => {}
            _ => continue,
        }
        return out;
    }
    out
}

/// `walk_parent(node, cb, initial_stack)` (`ast.js`). `cb` returns `Ok(true)` to skip the node's
/// children (a truthy return other than `walk_abort`).
pub fn walk_parent(
    node: &Node,
    cb: &mut dyn FnMut(&Node, &WalkInfo) -> Result<bool, String>,
    initial_stack: Option<&[Node]>,
) -> Result<(), String> {
    let mut to_visit: Vec<Node> = vec![node.clone()];
    let mut info = WalkInfo {
        stack: initial_stack.map(<[Node]>::to_vec).unwrap_or_default(),
        initial: initial_stack,
        current: node.clone(),
    };
    let mut parent_pop_indices: Vec<isize> = Vec::new();

    while let Some(current) = to_visit.pop() {
        info.current = current.clone();

        while let Some(top) = parent_pop_indices.last() {
            if to_visit.len() as isize != *top {
                break;
            }
            info.stack.pop();
            parent_pop_indices.pop();
        }

        if cb(&current, &info)? {
            continue;
        }

        let visit_length = to_visit.len();

        to_visit.extend(children_backwards(&current));

        // Push only if we're going to traverse the children
        if to_visit.len() > visit_length {
            info.stack.push(current);
            parent_pop_indices.push(visit_length as isize - 1);
        }
    }

    Ok(())
}

/// `first_in_statement(stack)`: whether the node at the top of the stack (the innermost node in
/// the current output) is lexically the first in a statement. `Err` when there is no `info`.
pub fn first_in_statement(info: Option<&WalkInfo>) -> Result<bool, String> {
    let info = info.ok_or(NO_INFO)?;
    let mut node = info.parent(-1).ok_or(NO_INFO)?;
    let mut i = 0;
    while let Some(p) = info.parent(i) {
        let is = |v: Val| matches!(v, Val::Node(ref n) if n.same(&node));
        if p.is(Kind::Statement) && is(p.get(Prop::body)) {
            return Ok(true);
        }
        if (p.is(Kind::Sequence)
            && matches!(p.get(Prop::expressions), Val::List(ref l)
                    if matches!(l.borrow().first(), Some(Val::Node(n)) if n.same(&node))))
            || (p.kind() == Kind::Call && is(p.get(Prop::expression)))
            || (p.is(Kind::PrefixedTemplateString) && is(p.get(Prop::prefix)))
            || (p.is(Kind::Dot) && is(p.get(Prop::expression)))
            || (p.is(Kind::Sub) && is(p.get(Prop::expression)))
            || (p.is(Kind::Chain) && is(p.get(Prop::expression)))
            || (p.is(Kind::Conditional) && is(p.get(Prop::condition)))
            || (p.is(Kind::Binary) && is(p.get(Prop::left)))
            || (p.is(Kind::UnaryPostfix) && is(p.get(Prop::expression)))
        {
            node = p;
        } else {
            return Ok(false);
        }
        i += 1;
    }
    // The loop ends when `parent(i)` is `undefined`: the function returns `undefined`.
    Ok(false)
}

/// `PRECEDENCE[op]` (`parse.js`).
fn precedence(op: &str) -> Option<u32> {
    const LEVELS: [&[&str]; 12] = [
        &["||"],
        &["??"],
        &["&&"],
        &["|"],
        &["^"],
        &["&"],
        &["==", "===", "!=", "!=="],
        &["<", ">", "<=", ">=", "in", "instanceof"],
        &[">>", "<<", ">>>"],
        &["+", "-"],
        &["*", "/", "%"],
        &["**"],
    ];
    LEVELS
        .iter()
        .position(|l| l.contains(&op))
        .map(|i| i as u32 + 1)
}

/// `this.needs_parens(info)` for a `Binary`, `Assign` or `DefaultAssign` (`output.js`).
/// `output.parent()` is `info.parent(0)`.
pub fn needs_parens_binary(this: &Node, info: Option<&WalkInfo>) -> Result<bool, String> {
    let info = info.ok_or(NO_INFO)?;
    let p = info.parent(0);
    let is_this = |v: Val| matches!(v, Val::Node(ref n) if n.same(this));
    if this.is(Kind::Assign) {
        // PARENS([ AST_Assign, AST_Conditional ], ...)
        if let Some(p) = &p {
            // !(a = false) → true
            if p.is(Kind::Unary) {
                return Ok(true);
            }
            // 1 + (a = 2) + 3 → 6, side effect setting a = 2
            if p.is(Kind::Binary) && !p.is(Kind::Assign) {
                return Ok(true);
            }
            // (a = func)() —or— new (a = Object)()
            if p.is(Kind::Call) && is_this(p.get(Prop::expression)) {
                return Ok(true);
            }
            // (a = foo) ? bar : baz
            if p.is(Kind::Conditional) && is_this(p.get(Prop::condition)) {
                return Ok(true);
            }
            // (a = foo)["prop"] —or— (a = foo).prop
            if p.is(Kind::PropAccess) && is_this(p.get(Prop::expression)) {
                return Ok(true);
            }
        }
        // ({a, b} = {a: 1, b: 2}), a destructuring assignment
        if let Some(left) = this.node(Prop::left)
            && left.is(Kind::Destructuring)
            && matches!(left.get(Prop::is_array), Val::Bool(false))
        {
            return Ok(true);
        }
        return Ok(false);
    }
    let Some(p) = p else {
        // `undefined instanceof ...` is false everywhere below
        return Ok(false);
    };
    // PARENS(AST_Binary, ...)
    // (foo && bar)()
    if p.is(Kind::Call) && is_this(p.get(Prop::expression)) {
        return Ok(true);
    }
    // typeof (foo && bar)
    if p.is(Kind::Unary) {
        return Ok(true);
    }
    // (foo && bar)["prop"], (foo && bar).prop
    if p.is(Kind::PropAccess) && is_this(p.get(Prop::expression)) {
        return Ok(true);
    }
    let op = this.str(Prop::operator);
    // this deals with precedence: 3 * (2 + 1)
    if p.is(Kind::Binary) {
        let parent_op = p.str(Prop::operator);
        let po = parent_op.as_deref();
        let o = op.as_deref();

        // It is forbidden for ?? to be used with || or && without parens.
        if o == Some("??") && (po == Some("||") || po == Some("&&")) {
            return Ok(true);
        }
        if po == Some("??") && (o == Some("||") || o == Some("&&")) {
            return Ok(true);
        }

        let pp = po.and_then(precedence);
        let sp = o.and_then(precedence);
        // `pp > sp` is false when either is undefined; `pp == sp` is true for two undefined.
        let gt = matches!((pp, sp), (Some(a), Some(b)) if a > b);
        if gt || (pp == sp && (is_this(p.get(Prop::right)) || po == Some("**"))) {
            return Ok(true);
        }
    }
    if p.is(Kind::PrivateIn) {
        let pp = precedence("in");
        let sp = op.as_deref().and_then(precedence);
        let gt = matches!((pp, sp), (Some(a), Some(b)) if a > b);
        if gt || (pp == sp && is_this(p.get(Prop::value))) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `list_overhead(array)`: count commas/semicolons necessary to show a list of
/// expressions/statements. `array.length` of something that is not an array throws.
pub fn list_overhead(array: &Val) -> Result<f64, String> {
    match array {
        Val::List(l) => {
            let n = l.borrow().len();
            Ok(if n == 0 { 0.0 } else { (n - 1) as f64 })
        }
        Val::Str(s) => {
            let n = js::length(s);
            Ok(if n == 0 { 0.0 } else { (n - 1) as f64 })
        }
        Val::Undef => Err("Cannot read properties of undefined (reading 'length')".into()),
        Val::Null => Err("Cannot read properties of null (reading 'length')".into()),
        // `.length` of anything else is `undefined`; `undefined && ...` is `undefined`, and
        // adding it makes the size `NaN`.
        _ => Ok(f64::NAN),
    }
}

/// `list_overhead(this.<p>)`.
fn overhead(node: &Node, p: Prop) -> Result<f64, String> {
    list_overhead(&node.get(p))
}

/// `lambda_modifiers(func)`.
pub fn lambda_modifiers(func: &Node) -> f64 {
    (if func.flag(Prop::is_generator) {
        1.0
    } else {
        0.0
    }) + (if func.flag(Prop::async_) { 6.0 } else { 0.0 })
}

/// `key_size(key)`.
pub fn key_size(key: &Val) -> f64 {
    match key {
        Val::Str(s) => js::length(s) as f64,
        _ => 0.0,
    }
}

/// `static_size(is_static)`.
pub fn static_size(is_static: &Val) -> f64 {
    if is_static.truthy() { 7.0 } else { 0.0 }
}

/// `String(v)` of a value a node property holds, for `value.toString().length`; `undefined` and `null` have no
/// `toString` and throw.
fn to_string_length(v: &Val) -> Result<f64, String> {
    fn text(v: &Val) -> String {
        match v {
            Val::Undef | Val::Null => String::new(),
            Val::Bool(b) => b.to_string(),
            Val::Num(n) => number_to_string(*n),
            Val::Str(s) => s.to_string(),
            Val::List(l) => l.borrow().iter().map(text).collect::<Vec<_>>().join(","),
            _ => "[object Object]".to_string(),
        }
    }
    match v {
        Val::Undef => Err("Cannot read properties of undefined (reading 'toString')".into()),
        Val::Null => Err("Cannot read properties of null (reading 'toString')".into()),
        v => Ok(js::length(&text(v)) as f64),
    }
}

/// `x.length` of a string property that must be there.
fn len_of(v: &Val) -> Result<f64, String> {
    match v {
        Val::Str(s) => Ok(js::length(s) as f64),
        Val::List(l) => Ok(l.borrow().len() as f64),
        Val::Undef => Err("Cannot read properties of undefined (reading 'length')".into()),
        Val::Null => Err("Cannot read properties of null (reading 'length')".into()),
        _ => Ok(f64::NAN),
    }
}

/// `node.is_braceless()` of `AST_Arrow`: `this.body[0] instanceof AST_Return && this.body[0].value`.
pub fn is_braceless(arrow: &Node) -> bool {
    match arrow.nodes(Prop::body).first() {
        Some(first) => first.is(Kind::Return) && first.get(Prop::value).truthy(),
        None => false,
    }
}

/// The module-level `mangle_options`, as the compressor tells it.
#[derive(Clone, Copy)]
struct Mangle<'a>(Option<&'a dyn SizeCompressor>);

impl Mangle<'_> {
    /// `mangle_options && this.thedef && !this.thedef.unmangleable(mangle_options)`.
    fn mangles(&self, sym: &Node) -> bool {
        match self.0 {
            Some(c) if c.has_mangle_options() => {
                let thedef = sym.get(Prop::thedef);
                thedef.truthy() && !c.unmangleable(&thedef)
            }
            _ => false,
        }
    }
}

/// `AST_Node.prototype.size = function (compressor, stack)`: the size of the node and everything
/// under it. `stack` is what the caller passes; without it the compressor's own stack is used.
pub fn size(
    node: &Node,
    compressor: Option<&dyn SizeCompressor>,
    stack: Option<&[Node]>,
) -> Result<f64, String> {
    let mangle = Mangle(compressor.filter(|c| c.has_mangle_options()));
    let compressor_stack: Option<Vec<Node>> = match (stack, compressor) {
        (None, Some(c)) => Some(c.stack()),
        _ => None,
    };
    let initial: Option<&[Node]> = stack.or(compressor_stack.as_deref());

    let mut total = 0.0;
    walk_parent(
        node,
        &mut |node, info| {
            total += size_with(node, Some(info), mangle)?;

            // Braceless arrow functions have fake "return" statements
            if node.is(Kind::Arrow) && is_braceless(node) {
                let value = node
                    .nodes(Prop::body)
                    .first()
                    .and_then(|r| r.node(Prop::value));
                if let Some(value) = value {
                    total += size_with(&value, Some(info), mangle)?;
                }
                return Ok(true);
            }
            Ok(false)
        },
        initial,
    )?;

    Ok(total)
}

/// `node._size(info)` with no compressor (so no mangle options): what `size.js` uses outside of a
/// `size` call.
pub fn _size(node: &Node, info: Option<&WalkInfo>) -> Result<f64, String> {
    size_with(node, info, Mangle(None))
}

/// `AST_ConciseMethod.prototype._size`.
fn concise_method_size(this: &Node) -> f64 {
    static_size(&this.get(Prop::static_)) + key_size(&this.get(Prop::key))
}

/// `this.static`. `AST_ClassPrivateProperty`'s constructor sets it, but its DEFNODE does not declare
/// it, so [`Prop::static_`] is not one of its properties: the parser keeps it as the extra
/// property `"static"` (`node.set_x("static", ..)`).
fn static_of(this: &Node) -> Val {
    if this.has(Prop::static_) {
        this.get(Prop::static_)
    } else {
        this.x("static")
    }
}

/// `AST_ClassProperty.prototype._size`.
fn class_property_size(this: &Node) -> f64 {
    static_size(&static_of(this))
        + (match this.get(Prop::key) {
            Val::Str(s) => js::length(&s) as f64 + 2.0,
            _ => 0.0,
        })
        + (if this.get(Prop::value).truthy() {
            1.0
        } else {
            0.0
        })
}

/// `AST_Symbol.prototype._size`.
fn symbol_size(this: &Node, mangle: Mangle) -> Result<f64, String> {
    if !mangle.mangles(this) {
        len_of(&this.get(Prop::name))
    } else {
        Ok(1.0)
    }
}

/// `value.toString().length` of a number.
fn number_length(x: f64) -> f64 {
    number_to_string(x).chars().count() as f64
}

fn size_with(this: &Node, info: Option<&WalkInfo>, mangle: Mangle) -> Result<f64, String> {
    let b = |c: bool, t: f64, f: f64| if c { t } else { f };
    for k in this.kind().chain() {
        return Ok(match k {
            Kind::Debugger => 8.0,
            // TODO string encoding stuff
            Kind::Directive => 2.0 + len_of(&this.get(Prop::value))?,
            Kind::Block => 2.0 + overhead(this, Prop::body)?,
            Kind::Toplevel => overhead(this, Prop::body)?,
            Kind::EmptyStatement => 1.0,
            Kind::LabeledStatement => 2.0, // x:
            Kind::Do => 9.0,
            Kind::While => 7.0,
            Kind::For => 8.0,
            // AST_ForOf inherits ^
            Kind::ForIn => 8.0,
            Kind::With => 6.0,
            Kind::Expansion => 3.0,
            Kind::Accessor => {
                lambda_modifiers(this)
                    + 4.0
                    + overhead(this, Prop::argnames)?
                    + overhead(this, Prop::body)?
            }
            Kind::Function => {
                let first = first_in_statement(info)?;
                (if first { 2.0 } else { 0.0 })
                    + lambda_modifiers(this)
                    + 12.0
                    + overhead(this, Prop::argnames)?
                    + overhead(this, Prop::body)?
            }
            Kind::Defun => {
                lambda_modifiers(this)
                    + 13.0
                    + overhead(this, Prop::argnames)?
                    + overhead(this, Prop::body)?
            }
            Kind::Arrow => {
                let mut args_and_arrow = 2.0 + overhead(this, Prop::argnames)?;

                let argnames = this.nodes(Prop::argnames);
                if !(argnames.len() == 1 && argnames[0].is(Kind::Symbol)) {
                    args_and_arrow += 2.0; // parens around the args
                }

                let body_overhead = if is_braceless(this) {
                    0.0
                } else {
                    overhead(this, Prop::body)? + 2.0
                };

                lambda_modifiers(this) + args_and_arrow + body_overhead
            }
            Kind::Destructuring => 2.0,
            Kind::TemplateString => {
                /* "${}" */
                2.0 + ((len_of(&this.get(Prop::segments))? / 2.0).floor() * 3.0)
            }
            Kind::TemplateSegment => len_of(&this.get(Prop::value))?,
            Kind::Return => b(this.get(Prop::value).truthy(), 7.0, 6.0),
            Kind::Throw => 6.0,
            Kind::Break => b(this.get(Prop::label).truthy(), 6.0, 5.0),
            Kind::Continue => b(this.get(Prop::label).truthy(), 9.0, 8.0),
            Kind::If => 4.0,
            Kind::Switch => 8.0 + overhead(this, Prop::body)?,
            Kind::Case => 5.0 + overhead(this, Prop::body)?,
            Kind::Default => 8.0 + overhead(this, Prop::body)?,
            Kind::Try => 3.0,
            Kind::Catch => {
                let mut size = 7.0 + overhead(this, Prop::body)?;
                if this.get(Prop::argname).truthy() {
                    size += 2.0;
                }
                size
            }
            Kind::Finally => 7.0 + overhead(this, Prop::body)?,
            Kind::Var => 4.0 + overhead(this, Prop::definitions)?,
            Kind::Let => 4.0 + overhead(this, Prop::definitions)?,
            Kind::Const => 6.0 + overhead(this, Prop::definitions)?,
            Kind::Using => {
                let await_size = b(this.get(Prop::await_).truthy(), 6.0, 0.0);
                await_size + 6.0 + overhead(this, Prop::definitions)?
            }
            Kind::VarDefLike => b(this.get(Prop::value).truthy(), 1.0, 0.0),
            // foreign name isn't mangled
            Kind::NameMapping => b(this.get(Prop::name).truthy(), 4.0, 0.0),
            Kind::Import => {
                // import
                let mut size = 6.0;

                if this.get(Prop::imported_name).truthy() {
                    size += 1.0;
                }

                // from
                if this.get(Prop::imported_name).truthy() || this.get(Prop::imported_names).truthy()
                {
                    size += 5.0;
                }

                // braces, and the commas
                if this.get(Prop::imported_names).truthy() {
                    size += 2.0 + overhead(this, Prop::imported_names)?;
                }

                size
            }
            Kind::ImportMeta => 11.0,
            Kind::DynamicImport => {
                // `import.` + phase + `()` + arg overhead
                let phase = this.get(Prop::phase);
                if phase.truthy() {
                    9.0 + len_of(&phase)? + overhead(this, Prop::args)?
                } else {
                    8.0 + overhead(this, Prop::args)?
                }
            }
            Kind::Export => {
                let mut size = 7.0 + b(this.get(Prop::is_default).truthy(), 8.0, 0.0);

                if let Some(value) = this.node(Prop::exported_value) {
                    // called without `info`
                    size += size_with(&value, None, mangle)?;
                }

                if this.get(Prop::exported_names).truthy() {
                    // Braces and commas
                    size += 2.0 + overhead(this, Prop::exported_names)?;
                }

                if this.get(Prop::module_name).truthy() {
                    // "from "
                    size += 5.0;
                }

                size
            }
            Kind::Call => {
                if this.get(Prop::optional).truthy() {
                    4.0 + overhead(this, Prop::args)?
                } else {
                    2.0 + overhead(this, Prop::args)?
                }
            }
            Kind::New => 6.0 + overhead(this, Prop::args)?,
            Kind::Sequence => overhead(this, Prop::expressions)?,
            Kind::Dot => {
                let len = len_of(&this.get(Prop::property))?;
                if this.get(Prop::optional).truthy() {
                    len + 2.0
                } else {
                    len + 1.0
                }
            }
            Kind::DotHash => {
                let len = len_of(&this.get(Prop::property))?;
                if this.get(Prop::optional).truthy() {
                    len + 3.0
                } else {
                    len + 2.0
                }
            }
            Kind::Sub => b(this.get(Prop::optional).truthy(), 4.0, 2.0),
            Kind::Unary => {
                let operator = this.str(Prop::operator);
                match operator.as_deref() {
                    Some("typeof") => 7.0,
                    Some("void") => 5.0,
                    _ => len_of(&this.get(Prop::operator))?,
                }
            }
            Kind::Binary => {
                let operator = this.str(Prop::operator);
                let op = operator.as_deref();
                if op == Some("in") {
                    return Ok(4.0);
                }

                let mut size = len_of(&this.get(Prop::operator))?;

                if (op == Some("+") || op == Some("-"))
                    && let Some(right) = this.node(Prop::right)
                    && right.is(Kind::Unary)
                    && right.str(Prop::operator).as_deref() == op
                {
                    // 1+ +a > needs space between the +
                    size += 1.0;
                }

                if needs_parens_binary(this, info)? {
                    size += 2.0;
                }

                size
            }
            Kind::Conditional => 3.0,
            Kind::Array => 2.0 + overhead(this, Prop::elements)?,
            Kind::Object => {
                let mut base = 2.0;
                if first_in_statement(info)? {
                    base += 2.0; // parens
                }
                base + overhead(this, Prop::properties)?
            }
            Kind::ObjectKeyVal => key_size(&this.get(Prop::key)) + 1.0,
            Kind::ObjectGetter | Kind::ObjectSetter => {
                5.0 + static_size(&this.get(Prop::static_)) + key_size(&this.get(Prop::key))
            }
            Kind::ConciseMethod => concise_method_size(this),
            Kind::PrivateMethod => concise_method_size(this) + 1.0,
            Kind::PrivateGetter | Kind::PrivateSetter => concise_method_size(this) + 4.0,
            Kind::PrivateIn => 5.0, // "#", and " in "
            Kind::Class => {
                b(this.get(Prop::name).truthy(), 8.0, 7.0)
                    + b(this.get(Prop::extends_).truthy(), 8.0, 0.0)
            }
            // "static{}" + semicolons
            Kind::ClassStaticBlock => 8.0 + overhead(this, Prop::body)?,
            Kind::ClassProperty => class_property_size(this),
            Kind::ClassPrivateProperty => class_property_size(this) + 1.0,
            // TODO take propmangle into account
            Kind::SymbolClassProperty => len_of(&this.get(Prop::name))?,
            Kind::SymbolRef | Kind::SymbolDeclaration => {
                if this.str(Prop::name).as_deref() == Some("arguments") {
                    return Ok(9.0);
                }
                symbol_size(this, mangle)?
            }
            Kind::Symbol => symbol_size(this, mangle)?,
            Kind::NewTarget => 10.0,
            Kind::SymbolImportForeign | Kind::SymbolExportForeign => len_of(&this.get(Prop::name))?,
            Kind::This => 4.0,
            Kind::Super => 5.0,
            Kind::String => len_of(&this.get(Prop::value))? + 2.0,
            Kind::Number => match this.get(Prop::value) {
                Val::Num(value) => {
                    if value == 0.0 {
                        1.0
                    } else if value > 0.0 && value.floor() == value {
                        (value.log10() + 1.0).floor()
                    } else {
                        number_length(value)
                    }
                }
                // `value.toString().length` of whatever else the property holds
                v => to_string_length(&v)?,
            },
            Kind::BigInt => len_of(&this.get(Prop::value))?,
            Kind::RegExp => match this.get(Prop::value) {
                // The parser stores `{ source, flags }`, a plain object: `value.toString()` is
                // "[object Object]", 15 characters, whatever the regexp is.
                Val::Regex(_) => 15.0,
                v => len_of(&v)?,
            },
            Kind::Null => 4.0,
            Kind::NaN => 3.0,
            Kind::Undefined => 6.0, // "void 0"
            Kind::Hole => 0.0,      // comma is taken into account by list_overhead()
            Kind::Infinity => 8.0,
            Kind::True => 4.0,
            Kind::False => 5.0,
            Kind::Await => 6.0,
            Kind::Yield => 6.0,
            // AST_Node.prototype._size = () => 0
            Kind::Node => 0.0,
            _ => continue,
        });
    }
    Ok(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(v: f64) -> Node {
        Node::new(Kind::Number, &[(Prop::value, Val::Num(v))])
    }

    #[test]
    fn numbers() {
        for (v, want) in [
            (0.0, 1.0),
            (7.0, 1.0),
            (10.0, 2.0),
            (999.0, 3.0),
            (1000.0, 4.0),
            (1.5, 3.0),
            (0.1, 3.0),
            (1e21, 22.0),
        ] {
            assert_eq!(size(&num(v), None, None).unwrap(), want, "{v}");
        }
    }

    /// `AST_Number._size` ends with `value.toString().length`, whatever `value` holds (a tree rebuilt from a
    /// dump, or a node a transform made badly): checked against Terser's `size.js` on the same nodes
    /// (`scripts/check-coverage/leaf/size.mjs` on `inputs/size/m-size-bad.js`).
    #[test]
    fn a_number_node_holding_something_else() {
        let with = |v: Val| size(&Node::new(Kind::Number, &[(Prop::value, v)]), None, None);
        assert_eq!(with(Val::from("str")), Ok(3.0));
        assert_eq!(with(Val::Bool(true)), Ok(4.0));
        assert_eq!(with(Val::Bool(false)), Ok(5.0));
        assert_eq!(with(Val::list(vec![Val::Num(1.0), Val::Num(2.5)])), Ok(5.0));
        // [1, undefined, null, "a", true].toString() is "1,,,a,true"
        let items = [
            Val::Num(1.0),
            Val::Undef,
            Val::Null,
            Val::from("a"),
            Val::Bool(true),
        ];
        assert_eq!(with(Val::list(items.to_vec())), Ok(10.0));
        assert_eq!(
            with(Val::Node(Node::new(Kind::This, &[]))),
            Ok(15.0),
            "[object Object]"
        );
        assert_eq!(
            with(Val::Undef),
            Err("Cannot read properties of undefined (reading 'toString')".to_string())
        );
        assert_eq!(
            with(Val::Null),
            Err("Cannot read properties of null (reading 'toString')".to_string())
        );
    }

    #[test]
    fn binary_in_a_binary() {
        // a - (b * c) is not parenthesized; (a - b) * c is.
        let sym = |n: &str| Node::new(Kind::SymbolRef, &[(Prop::name, n.into())]);
        let bin = |op: &str, l: Node, r: Node| {
            Node::new(
                Kind::Binary,
                &[
                    (Prop::operator, op.into()),
                    (Prop::left, l.into()),
                    (Prop::right, r.into()),
                ],
            )
        };
        let inner = bin("-", sym("a"), sym("b"));
        let outer = bin("*", inner, sym("c"));
        // `*` 1 + `(`..`)` 2 + `-` 1 + a + b + c
        assert_eq!(size(&outer, None, None).unwrap(), 1.0 + 2.0 + 1.0 + 3.0);
    }

    #[test]
    fn a_function_without_info_throws_like_javascript() {
        let f = Node::new(
            Kind::Function,
            &[
                (Prop::argnames, Val::list(vec![])),
                (Prop::body, Val::list(vec![])),
            ],
        );
        assert_eq!(_size(&f, None).unwrap_err(), NO_INFO);
        // inside `size` it has a stack and is not first in a statement.
        assert_eq!(size(&f, None, None).unwrap(), 12.0);
    }
}

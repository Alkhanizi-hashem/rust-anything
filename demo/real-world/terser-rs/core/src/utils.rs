//! What the code generator (`output.rs`) needs from `lib/utils/index.js`, `lib/utils/first_in_statement.js`
//! and the walkers of `lib/ast.js`. The module that ports the rest of `lib/utils` can add to this file
//! (or absorb it).
//!
//! Functions here, with the file they come from:
//! - `lib/utils/index.js`: [`make_node`], [`make_void_0`], [`regexp_source_fix`], [`sort_regexp_flags`],
//!   [`has_annotation`], [`set_annotation`], [`clear_annotation`], [`return_false`] / [`return_true`] are
//!   plain closures in Rust and are not here.
//! - `lib/utils/first_in_statement.js`: [`first_in_statement`], [`left_is_object`] (over [`ParentStack`],
//!   which `OutputStream` and a future `TreeWalker` implement).
//! - `lib/ast.js`: [`walk`], [`children_backwards`] (`_children_backwards`), [`WalkAction`].
use crate::js;
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::val::Val;

/// `make_node(ctor, orig, props)`: a new node of `kind` with `props`; `start` and `end` come from
/// `orig` when `props` does not give them.
pub fn make_node(kind: Kind, orig: Option<&Node>, props: &[(Prop, Val)]) -> Node {
    let n = Node::new(kind, props);
    if let Some(orig) = orig {
        for p in [Prop::start, Prop::end] {
            if !n.get(p).truthy() {
                n.set(p, orig.get(p));
            }
        }
    }
    n
}

/// `make_void_0(orig)`: `void 0`.
pub fn make_void_0(orig: Option<&Node>) -> Node {
    make_node(
        Kind::UnaryPrefix,
        orig,
        &[
            (Prop::operator, "void".into()),
            (
                Prop::expression,
                make_node(Kind::Number, orig, &[(Prop::value, Val::Num(0.0))]).into(),
            ),
        ],
    )
}

/// `node._annotations & annotation` (the bit flags of `_PURE`, `_INLINE`...).
pub fn has_annotation(node: &Node, annotation: u32) -> bool {
    (annotations(node) & annotation) != 0
}

fn annotations(node: &Node) -> u32 {
    match node.get(Prop::u_annotations) {
        Val::Num(n) => n as i64 as u32,
        _ => 0,
    }
}

/// `node._annotations |= annotation`.
pub fn set_annotation(node: &Node, annotation: u32) {
    if node.has(Prop::u_annotations) {
        node.set(
            Prop::u_annotations,
            Val::Num((annotations(node) | annotation) as f64),
        );
    }
}

/// `node._annotations &= ~annotation`.
pub fn clear_annotation(node: &Node, annotation: u32) {
    if node.has(Prop::u_annotations) {
        node.set(
            Prop::u_annotations,
            Val::Num((annotations(node) & !annotation) as f64),
        );
    }
}

fn is_line_terminator_escape(u: u16) -> Option<&'static str> {
    match u {
        0 => Some("0"),
        0x0a => Some("n"),
        0x0d => Some("r"),
        0x2028 => Some("u2028"),
        0x2029 => Some("u2029"),
        _ => None,
    }
}

/// `regexp_source_fix(source)`: escapes the line terminators and `\0` that V8 leaves raw in a regexp's
/// source, unless a backslash already escapes them.
pub fn regexp_source_fix(source: &str) -> String {
    let units = js::units(source);
    let back = u16::from(b'\\');
    let mut out: Vec<u16> = Vec::with_capacity(units.len());
    for (offset, &u) in units.iter().enumerate() {
        let Some(name) = is_line_terminator_escape(u) else {
            out.push(u);
            continue;
        };
        let escaped = offset >= 1
            && units[offset - 1] == back
            && (offset < 2 || units[offset - 2] != back || {
                // `/(?:^|[^\\])(?:\\{2})*$/` on the text before the backslash: an even run of them.
                let run = units[..offset - 1]
                    .iter()
                    .rev()
                    .take_while(|&&c| c == back)
                    .count();
                run % 2 == 0
            });
        if !escaped {
            out.push(back);
        }
        out.extend(name.encode_utf16());
    }
    js::from_units(&out)
}

/// `sort_regexp_flags(flags)`: the known flags in `dgimsuyv` order, then the others in the order they
/// first appear.
pub fn sort_regexp_flags(flags: &str) -> String {
    let mut seen: Vec<char> = Vec::new();
    for c in flags.chars() {
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    let mut out = String::new();
    for known in "dgimsuyv".chars() {
        if seen.contains(&known) {
            out.push(known);
        }
    }
    for c in seen {
        if !"dgimsuyv".contains(c) {
            out.push(c);
        }
    }
    out
}

/// Something with a stack of parents, as `TreeWalker` and `OutputStream` have: `parent(n)` is the
/// n-th parent of the node at the top of the stack, and `parent(-1)` is that node itself.
pub trait ParentStack {
    fn parent(&self, n: i32) -> Option<Node>;
}

fn is_node(v: Val, n: &Node) -> bool {
    matches!(v, Val::Node(m) if m.same(n))
}

/// `first_in_statement(stack)`: whether the node at the top of the stack is lexically the first
/// thing in a statement.
pub fn first_in_statement(stack: &dyn ParentStack) -> bool {
    let Some(mut node) = stack.parent(-1) else {
        return false;
    };
    let mut i = 0;
    while let Some(p) = stack.parent(i) {
        if p.is(Kind::Statement) && is_node(p.get(Prop::body), &node) {
            return true;
        }
        let k = p.kind();
        let first = (k.is_a(Kind::Sequence)
            && p.nodes(Prop::expressions)
                .first()
                .is_some_and(|e| e.same(&node)))
            || (k == Kind::Call && is_node(p.get(Prop::expression), &node))
            || (k.is_a(Kind::PrefixedTemplateString) && is_node(p.get(Prop::prefix), &node))
            || (k.is_a(Kind::Dot) && is_node(p.get(Prop::expression), &node))
            || (k.is_a(Kind::Sub) && is_node(p.get(Prop::expression), &node))
            || (k.is_a(Kind::Chain) && is_node(p.get(Prop::expression), &node))
            || (k.is_a(Kind::Conditional) && is_node(p.get(Prop::condition), &node))
            || (k.is_a(Kind::Binary) && is_node(p.get(Prop::left), &node))
            || (k.is_a(Kind::UnaryPostfix) && is_node(p.get(Prop::expression), &node));
        if first {
            node = p;
        } else {
            return false;
        }
        i += 1;
    }
    false
}

/// `left_is_object(node)`: whether the leftmost item of the expression is an object literal.
pub fn left_is_object(node: &Node) -> bool {
    let k = node.kind();
    let next = |p: Prop| node.node(p).is_some_and(|n| left_is_object(&n));
    if k.is_a(Kind::Object) {
        true
    } else if k.is_a(Kind::Sequence) {
        node.nodes(Prop::expressions)
            .first()
            .is_some_and(left_is_object)
    } else if k == Kind::Call {
        next(Prop::expression)
    } else if k.is_a(Kind::PrefixedTemplateString) {
        next(Prop::prefix)
    } else if k.is_a(Kind::Dot) || k.is_a(Kind::Sub) || k.is_a(Kind::Chain) {
        next(Prop::expression)
    } else if k.is_a(Kind::Conditional) {
        next(Prop::condition)
    } else if k.is_a(Kind::Binary) {
        next(Prop::left)
    } else if k.is_a(Kind::UnaryPostfix) {
        next(Prop::expression)
    } else {
        false
    }
}

/// What a `walk` callback decides (`undefined`, `true`, `walk_abort`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WalkAction {
    /// Go on into the node's children.
    Continue,
    /// `return true`: do not visit this node's children.
    SkipChildren,
    /// `return walk_abort`: stop the walk; `walk` returns `true`.
    Abort,
}

/// `walk(node, cb)` of `lib/ast.js`: depth-first, children in the order `_children_backwards` pushes
/// them for a stack. Returns whether the walk was aborted.
pub fn walk(node: &Node, mut cb: impl FnMut(&Node) -> WalkAction) -> bool {
    let mut to_visit = vec![node.clone()];
    while let Some(node) = to_visit.pop() {
        match cb(&node) {
            WalkAction::Abort => return true,
            WalkAction::SkipChildren => continue,
            WalkAction::Continue => {}
        }
        children_backwards(&node, &mut to_visit);
    }
    false
}

fn push_list(push: &mut Vec<Node>, node: &Node, p: Prop) {
    // `let i = list.length; while (i--) push(list[i])`
    for n in node.nodes(p).into_iter().rev() {
        push.push(n);
    }
}

fn push_opt(push: &mut Vec<Node>, node: &Node, p: Prop) {
    if let Some(n) = node.node(p) {
        push.push(n);
    }
}

/// `node._children_backwards(push)`: the nearest class that defines it wins.
pub fn children_backwards(node: &Node, push: &mut Vec<Node>) {
    for k in node.kind().chain() {
        match k {
            Kind::SimpleStatement => push_opt(push, node, Prop::body),
            Kind::Block => push_list(push, node, Prop::body),
            Kind::LabeledStatement => {
                push_opt(push, node, Prop::body);
                push_opt(push, node, Prop::label);
            }
            Kind::Do => {
                push_opt(push, node, Prop::condition);
                push_opt(push, node, Prop::body);
            }
            Kind::While => {
                push_opt(push, node, Prop::body);
                push_opt(push, node, Prop::condition);
            }
            Kind::For => {
                push_opt(push, node, Prop::body);
                push_opt(push, node, Prop::step);
                push_opt(push, node, Prop::condition);
                push_opt(push, node, Prop::init);
            }
            Kind::ForIn => {
                push_opt(push, node, Prop::body);
                push_opt(push, node, Prop::object);
                push_opt(push, node, Prop::init);
            }
            Kind::With => {
                push_opt(push, node, Prop::body);
                push_opt(push, node, Prop::expression);
            }
            Kind::Expansion
            | Kind::Await
            | Kind::Yield
            | Kind::Dot
            | Kind::DotHash
            | Kind::Chain
            | Kind::Unary => push_opt(push, node, Prop::expression),
            Kind::Destructuring => push_list(push, node, Prop::names),
            Kind::TemplateString => push_list(push, node, Prop::segments),
            Kind::Exit => push_opt(push, node, Prop::value),
            Kind::LoopControl => push_opt(push, node, Prop::label),
            Kind::If => {
                push_opt(push, node, Prop::alternative);
                push_opt(push, node, Prop::body);
                push_opt(push, node, Prop::condition);
            }
            Kind::Switch | Kind::Case => {
                push_list(push, node, Prop::body);
                push_opt(push, node, Prop::expression);
            }
            Kind::Try => {
                push_opt(push, node, Prop::bfinally);
                push_opt(push, node, Prop::bcatch);
                push_opt(push, node, Prop::body);
            }
            Kind::Catch => {
                push_list(push, node, Prop::body);
                push_opt(push, node, Prop::argname);
            }
            Kind::DefinitionsLike => push_list(push, node, Prop::definitions),
            Kind::VarDefLike => {
                push_opt(push, node, Prop::value);
                push_opt(push, node, Prop::name);
            }
            Kind::NameMapping => {
                push_opt(push, node, Prop::name);
                push_opt(push, node, Prop::foreign_name);
            }
            Kind::Sequence => push_list(push, node, Prop::expressions),
            Kind::Sub => {
                push_opt(push, node, Prop::property);
                push_opt(push, node, Prop::expression);
            }
            Kind::Binary => {
                push_opt(push, node, Prop::right);
                push_opt(push, node, Prop::left);
            }
            Kind::Array => push_list(push, node, Prop::elements),
            Kind::Object => push_list(push, node, Prop::properties),
            Kind::ObjectProperty => {
                push_opt(push, node, Prop::value);
                push_opt(push, node, Prop::key);
            }
            Kind::Class => {
                push_list(push, node, Prop::properties);
                push_opt(push, node, Prop::extends_);
                push_opt(push, node, Prop::name);
            }
            Kind::ClassProperty => {
                push_opt(push, node, Prop::value);
                push_opt(push, node, Prop::key);
            }
            Kind::ClassPrivateProperty => push_opt(push, node, Prop::value),
            Kind::PrivateIn => {
                push_opt(push, node, Prop::value);
                push_opt(push, node, Prop::key);
            }
            Kind::ClassStaticBlock => push_list(push, node, Prop::body),
            Kind::Lambda => {
                push_list(push, node, Prop::body);
                push_list(push, node, Prop::argnames);
                push_opt(push, node, Prop::name);
            }
            Kind::PrefixedTemplateString => {
                push_opt(push, node, Prop::template_string);
                push_opt(push, node, Prop::prefix);
            }
            Kind::Import => {
                push_opt(push, node, Prop::module_name);
                push_list(push, node, Prop::imported_names);
                push_opt(push, node, Prop::imported_name);
            }
            Kind::DynamicImport => push_list(push, node, Prop::args),
            Kind::Export => {
                push_opt(push, node, Prop::module_name);
                push_list(push, node, Prop::exported_names);
                push_opt(push, node, Prop::exported_value);
                push_opt(push, node, Prop::exported_definition);
            }
            Kind::Call => {
                push_list(push, node, Prop::args);
                push_opt(push, node, Prop::expression);
            }
            Kind::Conditional => {
                push_opt(push, node, Prop::alternative);
                push_opt(push, node, Prop::consequent);
                push_opt(push, node, Prop::condition);
            }
            _ => continue,
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regexp_source_fix_escapes_unescaped_terminators() {
        assert_eq!(regexp_source_fix("a\nb"), "a\\nb");
        assert_eq!(regexp_source_fix("a\\\nb"), "a\\nb");
        assert_eq!(regexp_source_fix("a\\\\\nb"), "a\\\\\\nb");
        assert_eq!(regexp_source_fix("\0"), "\\0");
    }

    #[test]
    fn regexp_flags_are_sorted() {
        assert_eq!(sort_regexp_flags("yig"), "giy");
        assert_eq!(sort_regexp_flags("zgx"), "gzx");
    }
}

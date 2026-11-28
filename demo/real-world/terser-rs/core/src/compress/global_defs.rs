//! `lib/compress/global-defs.js`: `global_defs` (`--define`): replace references to globals with
//! constants, before the compressor runs.
//!
//! The option is `Val::Any` holding a [`crate::compress::JsObject`] (`name -> value`): a value is a
//! `Val::Node` (parsed from `"@name": "code"`), a primitive, a `Val::List` (array) or another
//! `JsObject` (object).
use crate::compress::common::make_node_from_constant;
use crate::compress::inference::is_lhs;
use crate::compress::{Compressor, JsObject, val_obj};
use crate::kinds::{Kind, Prop};
use crate::node::Node;
use crate::scope::{JsError, ScopeOptions};
use crate::transform::{Out, TreeTransformer, ast_clone, make_node};
use crate::val::Val;
use crate::walk::Visitor;

/// The own enumerable string keys of an object in `for ... in` order: integer-like keys ascending,
/// then the others in insertion order.
fn object_keys(o: &JsObject) -> Vec<std::rc::Rc<str>> {
    let keys: Vec<std::rc::Rc<str>> = o.borrow().keys().cloned().collect();
    let mut ints: Vec<(u64, std::rc::Rc<str>)> = Vec::new();
    let mut rest = Vec::new();
    for k in keys {
        match k.parse::<u64>() {
            Ok(n) if n.to_string() == *k && n < 4294967295 => ints.push((n, k)),
            _ => rest.push(k),
        }
    }
    ints.sort_by_key(|x| x.0);
    ints.into_iter().map(|x| x.1).chain(rest).collect()
}

fn to_node(value: &Val, orig: &Node) -> Node {
    if let Val::Node(n) = value {
        let n = if !n.is(Kind::Constant) {
            // Value may be a function, an array including functions and even a complex assign / block expression,
            // so it should never be shared in different places.
            // Otherwise wrong information may be used in the compression phase
            ast_clone(n, true)
        } else {
            n.clone()
        };
        let props: Vec<(Prop, Val)> = n.kind().props().iter().map(|p| (*p, n.get(*p))).collect();
        return make_node(n.kind(), Some(orig), &props);
    }
    if let Val::List(l) = value {
        let elements: Vec<Node> = l.borrow().iter().map(|v| to_node(v, orig)).collect();
        return make_node(
            Kind::Array,
            Some(orig),
            &[(Prop::elements, Val::nodes(elements))],
        );
    }
    if let Some(o) = val_obj(value) {
        let mut props = Vec::new();
        for key in object_keys(&o) {
            let v = o.borrow().get(&key).cloned().unwrap_or_default();
            props.push(make_node(
                Kind::ObjectKeyVal,
                Some(orig),
                &[
                    (Prop::key, Val::Str(key.clone())),
                    (Prop::value, Val::Node(to_node(&v, orig))),
                ],
            ));
        }
        return make_node(
            Kind::Object,
            Some(orig),
            &[(Prop::properties, Val::nodes(props))],
        );
    }
    if matches!(value, Val::Regex(_)) {
        // `typeof /x/ == "object"` with no own enumerable properties
        return make_node(
            Kind::Object,
            Some(orig),
            &[(Prop::properties, Val::nodes(Vec::new()))],
        );
    }
    make_node_from_constant(value, orig)
}

/// `node._find_defs(compressor, suffix)`.
fn find_defs(node: &Node, compressor: &Compressor, suffix: &str) -> Option<Node> {
    for k in node.kind().chain() {
        match k {
            Kind::Chain => return find_defs(&node.node(Prop::expression)?, compressor, suffix),
            Kind::Dot => {
                let property = node.str(Prop::property)?;
                return find_defs(
                    &node.node(Prop::expression)?,
                    compressor,
                    &format!(".{property}{suffix}"),
                );
            }
            Kind::SymbolDeclaration => return None,
            Kind::SymbolRef => {
                if !node.global() {
                    return None;
                }
                let defines = val_obj(&compressor.option("global_defs"))?;
                let name = format!("{}{}", node.str(Prop::name)?, suffix);
                let v = defines.borrow().get(&name).cloned()?;
                return Some(to_node(&v, node));
            }
            Kind::ImportMeta => {
                let defines = val_obj(&compressor.option("global_defs"))?;
                let name = format!("import.meta{suffix}");
                let v = defines.borrow().get(&name).cloned()?;
                return Some(to_node(&v, node));
            }
            Kind::Node => return None,
            _ => {}
        }
    }
    None
}

/// `toplevel.resolve_defines(compressor)`.
pub fn resolve_defines(toplevel: &Node, compressor: &mut Compressor) -> Result<Node, JsError> {
    if !compressor.option_bool("global_defs") {
        return Ok(toplevel.clone());
    }
    toplevel.figure_out_scope(
        &ScopeOptions {
            ie8: compressor.option_bool("ie8"),
            safari10: false,
            module: false,
        },
        None,
        None,
    )?;
    let comp: &Compressor = compressor;
    let mut tw = TreeTransformer::with_before((), |tw, node, _in_list| {
        let def = find_defs(node, comp, "")?;
        let mut level = 0;
        let mut child = node.clone();
        let mut parent;
        loop {
            parent = tw.parent(level);
            level += 1;
            let Some(p) = &parent else {
                break;
            };
            if !p.is(Kind::PropAccess) {
                break;
            }
            if !p.node(Prop::expression).is_some_and(|e| e.same(&child)) {
                break;
            }
            child = p.clone();
        }
        if is_lhs(&child, parent.as_ref()).is_some() {
            return None;
        }
        Some(Out::Node(def))
    });
    Ok(toplevel
        .transform(&mut tw)
        .node()
        .unwrap_or_else(|| toplevel.clone()))
}

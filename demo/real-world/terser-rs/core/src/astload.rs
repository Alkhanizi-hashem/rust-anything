//! A loader for AST dumps that keeps `_annotations` on every class (see [`node_from_json_annotated`]).
use crate::astjson::node_from_json;
use crate::kinds::ALL_KINDS;
use crate::node::Node;
use crate::val::Val;
use crate::{Kind, Prop};
use serde_json::Value;

/// `astjson::node_from_json` for trees whose nodes carry `_annotations` on classes that do not declare
/// the property (`Dot`, `Sub`, strings, object properties: their constructors copy it, see
/// `walk::annotations`). `node_from_json` drops it (and trips a debug assertion); until it keeps it
/// as the extra `_annotations`, use this when the tree comes from a parser that annotates.
pub fn node_from_json_annotated(v: &Value) -> Node {
    fn kind_of(o: &serde_json::Map<String, Value>) -> Option<Kind> {
        let name = o.get("_")?.as_str()?;
        ALL_KINDS.iter().copied().find(|k| &k.name()[4..] == name)
    }
    fn strip(v: &mut Value, out: &mut Vec<Option<f64>>) {
        match v {
            Value::Object(o) => {
                if let Some(k) = kind_of(o) {
                    let a = if k.props().contains(&Prop::u_annotations) {
                        None
                    } else {
                        o.remove("_annotations").and_then(|a| a.as_f64())
                    };
                    out.push(a);
                }
                for (_, c) in o.iter_mut() {
                    strip(c, out);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|c| strip(c, out)),
            _ => {}
        }
    }
    fn apply(n: &Node, it: &mut std::vec::IntoIter<Option<f64>>) {
        if let Some(Some(a)) = it.next() {
            n.set_x("_annotations", Val::Num(a));
        }
        let mut props: Vec<Prop> = n.kind().props().to_vec();
        props.sort_by_key(|p| p.name());
        // `ClassStaticBlock` lists `body` and `block_scope` twice (as `PROPS` does in ast.js).
        props.dedup();
        for p in props {
            match n.get(p) {
                Val::Node(c) => apply(&c, it),
                Val::List(l) => {
                    let items: Vec<Val> = l.borrow().clone();
                    for i in items {
                        if let Val::Node(c) = i {
                            apply(&c, it);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut v2 = v.clone();
    let mut ann = Vec::new();
    strip(&mut v2, &mut ann);
    let n = node_from_json(&v2);
    apply(&n, &mut ann.into_iter());
    n
}

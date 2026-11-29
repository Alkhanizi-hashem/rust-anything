//! `AST_Node` and its subclasses, as one reference-counted struct.
use crate::kinds::{ALL_KINDS, Kind, NKINDS, NPROPS, Prop};
use crate::val::Val;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

/// For each kind, the slot of each property (255 = the kind does not have it).
fn slot_table() -> &'static [[u8; NPROPS]; NKINDS] {
    static T: OnceLock<[[u8; NPROPS]; NKINDS]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [[255u8; NPROPS]; NKINDS];
        for k in ALL_KINDS {
            for (i, p) in k.props().iter().enumerate() {
                t[k as usize][*p as usize] = i as u8;
            }
        }
        t
    })
}

impl Kind {
    /// `node instanceof AST_<other>`.
    pub fn is_a(self, other: Kind) -> bool {
        let mut k = Some(self);
        while let Some(c) = k {
            if c == other {
                return true;
            }
            k = c.base();
        }
        false
    }
    /// The class and its parents, nearest first: the order a method is looked up in.
    pub fn chain(self) -> impl Iterator<Item = Kind> {
        std::iter::successors(Some(self), |k| k.base())
    }
}

pub struct NodeData {
    pub kind: Kind,
    vals: RefCell<Vec<Val>>,
    /// `node.flags`: Terser's bit flags on a node.
    pub flags: Cell<u32>,
    /// Properties a module adds to nodes that the class does not declare (`fixed`, `_squeezed`,
    /// `is_generator`...), by their JavaScript names.
    extra: RefCell<HashMap<&'static str, Val>>,
}

/// A node. Cloning is cheap and gives the same node (`===` is [`Node::same`]).
#[derive(Clone)]
pub struct Node(pub Rc<NodeData>);

impl Node {
    /// `new AST_<kind>({ ...props })`: properties not listed are `undefined`.
    pub fn new(kind: Kind, props: &[(Prop, Val)]) -> Node {
        let n = Node(Rc::new(NodeData {
            kind,
            vals: RefCell::new(vec![Val::Undef; kind.props().len()]),
            flags: Cell::new(0),
            extra: RefCell::new(HashMap::new()),
        }));
        for (p, v) in props {
            n.set(*p, v.clone());
        }
        n
    }
    pub fn kind(&self) -> Kind {
        self.0.kind
    }
    /// `this instanceof AST_<k>`.
    pub fn is(&self, k: Kind) -> bool {
        self.0.kind.is_a(k)
    }
    /// `a === b`.
    pub fn same(&self, other: &Node) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
    pub fn has(&self, p: Prop) -> bool {
        slot_table()[self.0.kind as usize][p as usize] != 255
    }
    /// `node.<prop>`; `undefined` when the class has no such property.
    pub fn get(&self, p: Prop) -> Val {
        match slot_table()[self.0.kind as usize][p as usize] {
            255 => Val::Undef,
            i => self.0.vals.borrow()[i as usize].clone(),
        }
    }
    /// `node.<prop> = v`. A class without that property drops the write (check with [`Node::has`]).
    pub fn set(&self, p: Prop, v: Val) {
        if let i @ 0..=254 = slot_table()[self.0.kind as usize][p as usize] {
            self.0.vals.borrow_mut()[i as usize] = v;
        } else {
            debug_assert!(false, "{} has no property {}", self.0.kind.name(), p.name());
        }
    }
    pub fn node(&self, p: Prop) -> Option<Node> {
        self.get(p).as_node()
    }
    pub fn str(&self, p: Prop) -> Option<Rc<str>> {
        match self.get(p) {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn flag(&self, p: Prop) -> bool {
        self.get(p).truthy()
    }
    /// The nodes of an array property.
    pub fn nodes(&self, p: Prop) -> Vec<Node> {
        self.get(p).node_vec()
    }
    pub fn flags(&self) -> u32 {
        self.0.flags.get()
    }
    pub fn set_flags(&self, f: u32) {
        self.0.flags.set(f)
    }
    /// `node.<name>` for a property that is not declared by the class.
    pub fn x(&self, name: &'static str) -> Val {
        self.0
            .extra
            .borrow()
            .get(name)
            .cloned()
            .unwrap_or(Val::Undef)
    }
    /// Drops every property a module added to the node (`fixed`, `_squeezed`...).
    pub fn clear_extra(&self) {
        self.0.extra.borrow_mut().clear();
    }
    pub fn set_x(&self, name: &'static str, v: Val) {
        self.0.extra.borrow_mut().insert(name, v);
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Node) -> bool {
        self.same(other)
    }
}
impl Eq for Node {}
impl std::hash::Hash for Node {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Rc::as_ptr(&self.0) as usize).hash(state)
    }
}
impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0.kind.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `String(new AST_This().constructor.name)` is `AST_This`: nodes print as their class.
    #[test]
    fn a_node_prints_as_its_class() {
        let n = Node::new(Kind::This, &[]);
        assert_eq!(format!("{n:?}"), "AST_This");
        assert_eq!(
            format!("{:?}", Node::new(Kind::SymbolRef, &[])),
            "AST_SymbolRef"
        );
    }
}

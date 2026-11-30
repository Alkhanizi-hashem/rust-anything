//! JavaScript-like values for node properties and the odd local a ported function needs.
use crate::node::Node;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A JS array: shared and mutable, as in the original (`node.body` is the same array everywhere
/// it was passed to).
pub type List = Rc<RefCell<Vec<Val>>>;

#[derive(Clone, Default)]
pub enum Val {
    #[default]
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    /// A JS string. Lone surrogates are stored as U+10D800..U+10DFFF, see [`crate::js`].
    Str(Rc<str>),
    Node(Node),
    List(List),
    Token(Rc<Token>),
    /// A regular expression literal's source and flags.
    Regex(Rc<(Rc<str>, Rc<str>)>),
    /// Anything a module keeps on a node that is not a JS value (a `SymbolDef`, a `Map`).
    Any(Rc<dyn std::any::Any>),
}

impl Val {
    pub fn str(s: &str) -> Val {
        Val::Str(Rc::from(s))
    }
    pub fn list(items: Vec<Val>) -> Val {
        Val::List(Rc::new(RefCell::new(items)))
    }
    pub fn nodes(items: impl IntoIterator<Item = Node>) -> Val {
        Val::list(items.into_iter().map(Val::Node).collect())
    }
    pub fn is_undef(&self) -> bool {
        matches!(self, Val::Undef)
    }
    /// `x == null`.
    pub fn is_nullish(&self) -> bool {
        matches!(self, Val::Undef | Val::Null)
    }
    /// JS truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            Val::Undef | Val::Null => false,
            Val::Bool(b) => *b,
            Val::Num(n) => !(*n == 0.0 || n.is_nan()),
            Val::Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    pub fn as_node(&self) -> Option<Node> {
        match self {
            Val::Node(n) => Some(n.clone()),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_num(&self) -> Option<f64> {
        match self {
            Val::Num(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> bool {
        self.truthy()
    }
    pub fn as_list(&self) -> Option<List> {
        match self {
            Val::List(l) => Some(l.clone()),
            _ => None,
        }
    }
    /// The nodes of an array property (non-node items skipped); empty for anything else.
    pub fn node_vec(&self) -> Vec<Node> {
        match self {
            Val::List(l) => l.borrow().iter().filter_map(Val::as_node).collect(),
            _ => Vec::new(),
        }
    }
}

impl From<Node> for Val {
    fn from(n: Node) -> Val {
        Val::Node(n)
    }
}
impl From<&str> for Val {
    fn from(s: &str) -> Val {
        Val::str(s)
    }
}
impl From<String> for Val {
    fn from(s: String) -> Val {
        Val::Str(Rc::from(s))
    }
}
impl From<bool> for Val {
    fn from(b: bool) -> Val {
        Val::Bool(b)
    }
}
impl From<f64> for Val {
    fn from(n: f64) -> Val {
        Val::Num(n)
    }
}
impl From<Option<Node>> for Val {
    fn from(n: Option<Node>) -> Val {
        n.map_or(Val::Undef, Val::Node)
    }
}

/// `AST_Token` (`lib/ast.js`). Fields that the parser fills in after creating the token are cells.
pub struct Token {
    pub ty: Rc<str>,
    pub value: Val,
    pub line: usize,
    pub col: usize,
    pub pos: usize,
    pub nlb: Cell<bool>,
    pub comments_before: RefCell<Option<List>>,
    pub comments_after: RefCell<Option<List>>,
    pub file: Option<Rc<str>>,
    /// `""`, `"'"` or `"\""`: the quote a string token was written with.
    pub quote: RefCell<Rc<str>>,
    pub template_end: Cell<bool>,
    /// `raw` of a template or bigint token, when the parser keeps it.
    pub raw: RefCell<Option<Rc<str>>>,
    /// Comment tokens: `comment1` (`//`), `comment2` (`/* */`) and where `\n` follows.
    pub end_of_line: Cell<bool>,
    /// Where the token ends (line, column): Terser 5.51.4 does not keep it, the acorn stand-in does.
    pub end_at: Cell<(usize, usize)>,
}

impl Token {
    pub fn new(ty: &str, value: Val, line: usize, col: usize, pos: usize, nlb: bool) -> Token {
        Token {
            ty: Rc::from(ty),
            value,
            line,
            col,
            pos,
            nlb: Cell::new(nlb),
            comments_before: RefCell::new(None),
            comments_after: RefCell::new(None),
            file: None,
            quote: RefCell::new(Rc::from("")),
            template_end: Cell::new(false),
            raw: RefCell::new(None),
            end_of_line: Cell::new(false),
            end_at: Cell::new((0, 0)),
        }
    }
}

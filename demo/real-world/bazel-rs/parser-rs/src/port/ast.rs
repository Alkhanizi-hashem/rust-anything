//! The syntax tree, with the offsets each Java node class reports (`getStartOffset`,
//! `getEndOffset`). Offsets count UTF-16 code units.

use super::lexer::Units;

#[derive(Clone)]
pub struct Ident {
    pub name: Units,
    pub off: usize,
    /// Identifies the node: a clone is the same node (`load("a", "b")` has one for both names).
    pub uid: usize,
}

impl Ident {
    pub fn start(&self) -> usize {
        self.off
    }
    pub fn end(&self) -> usize {
        self.off + self.name.len()
    }
}

/// An int literal's value: the narrowest of Integer, Long and BigInteger (decimal text).
#[derive(Clone)]
pub enum Num {
    Int(i32),
    Long(i64),
    Big(String),
}

#[derive(Clone)]
pub struct StrLit {
    pub start: usize,
    pub value: Units,
    pub end: usize,
}

#[derive(Clone)]
pub struct Docs {
    /// `(offset, text)` of each comment line.
    pub lines: Vec<(usize, Units)>,
}

#[derive(Clone)]
pub struct Entry {
    pub key: Expr,
    pub colon: usize,
    pub value: Expr,
}

impl Entry {
    pub fn start(&self) -> usize {
        self.key.start()
    }
    pub fn end(&self) -> usize {
        self.value.end()
    }
}

#[derive(Clone)]
pub enum Clause {
    For { off: usize, vars: Expr, seq: Expr },
    If { off: usize, cond: Expr },
}

impl Clause {
    pub fn start(&self) -> usize {
        match self {
            Clause::For { off, .. } | Clause::If { off, .. } => *off,
        }
    }
    pub fn end(&self) -> usize {
        match self {
            Clause::For { seq, .. } => seq.end(),
            Clause::If { cond, .. } => cond.end(),
        }
    }
}

#[derive(Clone)]
pub enum Arg {
    Pos(Expr),
    Kw(Ident, Expr),
    Star(usize, Expr),
    StarStar(usize, Expr),
}

impl Arg {
    pub fn start(&self) -> usize {
        match self {
            Arg::Pos(v) => v.start(),
            Arg::Kw(id, _) => id.start(),
            Arg::Star(o, _) | Arg::StarStar(o, _) => *o,
        }
    }
    pub fn end(&self) -> usize {
        match self {
            Arg::Pos(v) | Arg::Kw(_, v) | Arg::Star(_, v) | Arg::StarStar(_, v) => v.end(),
        }
    }
}

#[derive(Clone)]
pub enum Param {
    Mand {
        id: Ident,
        ty: Option<Expr>,
    },
    Opt {
        id: Ident,
        ty: Option<Expr>,
        default: Expr,
    },
    Star {
        off: usize,
        id: Option<Ident>,
        ty: Option<Expr>,
    },
    StarStar {
        off: usize,
        id: Ident,
        ty: Option<Expr>,
    },
}

impl Param {
    pub fn start(&self) -> usize {
        match self {
            Param::Mand { id, .. } | Param::Opt { id, .. } => id.start(),
            Param::Star { off, .. } | Param::StarStar { off, .. } => *off,
        }
    }
    /// `None` for a bare `*`, whose `getEndOffset` throws a NullPointerException in Bazel.
    pub fn end(&self) -> Option<usize> {
        Some(match self {
            Param::Mand { id, ty } | Param::StarStar { id, ty, .. } => {
                ty.as_ref().map_or(id.end(), Expr::end)
            }
            Param::Opt { default, .. } => default.end(),
            Param::Star { id, ty, .. } => match (ty, id) {
                (Some(t), _) => t.end(),
                (None, Some(id)) => id.end(),
                (None, None) => return None,
            },
        })
    }
}

#[derive(Clone)]
pub enum Expr {
    Ident(Ident),
    Int {
        start: usize,
        end: usize,
        value: Num,
    },
    Float {
        start: usize,
        end: usize,
        value: f64,
    },
    Str(StrLit),
    Ellipsis(usize),
    List {
        tuple: bool,
        lbracket: i64,
        elems: Vec<Expr>,
        rbracket: i64,
    },
    Dict {
        lbrace: usize,
        entries: Vec<Entry>,
        rbrace: usize,
    },
    Comp {
        is_dict: bool,
        lbracket: usize,
        body: Box<CompBody>,
        clauses: Vec<Clause>,
        rbracket: usize,
    },
    Unary {
        op: &'static str,
        off: usize,
        x: Box<Expr>,
    },
    Binary {
        x: Box<Expr>,
        op: &'static str,
        op_off: usize,
        y: Box<Expr>,
    },
    Cond {
        then: Box<Expr>,
        cond: Box<Expr>,
        other: Box<Expr>,
    },
    Call {
        function: Box<Expr>,
        lparen: usize,
        args: Vec<Arg>,
        rparen: usize,
    },
    Dot {
        object: Box<Expr>,
        dot: usize,
        field: Ident,
    },
    Index {
        object: Box<Expr>,
        lbracket: usize,
        key: Box<Expr>,
        rbracket: usize,
    },
    Slice {
        object: Box<Expr>,
        lbracket: usize,
        start: Option<Box<Expr>>,
        stop: Option<Box<Expr>>,
        step: Option<Box<Expr>>,
        rbracket: usize,
    },
    Lambda {
        off: usize,
        params: Vec<Param>,
        body: Box<Expr>,
    },
    Cast {
        off: usize,
        ty: Box<Expr>,
        value: Box<Expr>,
        rparen: usize,
    },
    IsInstance {
        off: usize,
        value: Box<Expr>,
        ty: Box<Expr>,
        rparen: usize,
    },
    TypeApp {
        constructor: Ident,
        args: Vec<Expr>,
        rbracket: usize,
    },
}

#[derive(Clone)]
pub enum CompBody {
    Expr(Expr),
    Entry(Entry),
}

impl Expr {
    pub fn start(&self) -> usize {
        match self {
            Expr::Ident(i) => i.start(),
            Expr::Int { start, .. } | Expr::Float { start, .. } => *start,
            Expr::Str(s) => s.start,
            Expr::Ellipsis(o) => *o,
            Expr::List {
                lbracket, elems, ..
            } => {
                if *lbracket < 0 {
                    elems[0].start()
                } else {
                    *lbracket as usize
                }
            }
            Expr::Dict { lbrace, .. } => *lbrace,
            Expr::Comp { lbracket, .. } => *lbracket,
            Expr::Unary { off, .. } => *off,
            Expr::Binary { x, .. } => x.start(),
            Expr::Cond { then, .. } => then.start(),
            Expr::Call { function, .. } => function.start(),
            Expr::Dot { object, .. } => object.start(),
            Expr::Index { object, .. } | Expr::Slice { object, .. } => object.start(),
            Expr::Lambda { off, .. } | Expr::Cast { off, .. } | Expr::IsInstance { off, .. } => {
                *off
            }
            Expr::TypeApp { constructor, .. } => constructor.start(),
        }
    }

    pub fn end(&self) -> usize {
        match self {
            Expr::Ident(i) => i.end(),
            Expr::Int { end, .. } | Expr::Float { end, .. } => *end,
            Expr::Str(s) => s.end,
            Expr::Ellipsis(o) => o + 3,
            Expr::List {
                rbracket, elems, ..
            } => {
                if *rbracket < 0 {
                    elems[elems.len() - 1].end()
                } else {
                    *rbracket as usize + 1
                }
            }
            Expr::Dict { rbrace, .. } => rbrace + 1,
            Expr::Comp { rbracket, .. } => rbracket + 1,
            Expr::Unary { x, .. } => x.end(),
            Expr::Binary { y, .. } => y.end(),
            Expr::Cond { other, .. } => other.end(),
            Expr::Call { rparen, .. } => rparen + 1,
            Expr::Dot { field, .. } => field.end(),
            Expr::Index { rbracket, .. } | Expr::Slice { rbracket, .. } => rbracket + 1,
            Expr::Lambda { body, .. } => body.end(),
            Expr::Cast { rparen, .. } | Expr::IsInstance { rparen, .. } => rparen + 1,
            Expr::TypeApp { rbracket, .. } => rbracket + 1,
        }
    }
}

#[derive(Clone)]
pub enum Stmt {
    Assign {
        lhs: Expr,
        ty: Option<Expr>,
        op: Option<&'static str>,
        op_off: usize,
        rhs: Expr,
        docs: Option<Docs>,
    },
    Expr(Expr),
    Flow {
        kind: &'static str,
        off: usize,
    },
    For {
        off: usize,
        vars: Expr,
        collection: Expr,
        body: Vec<Stmt>,
    },
    If {
        elif: bool,
        off: usize,
        cond: Expr,
        then: Vec<Stmt>,
        other: Option<Vec<Stmt>>,
    },
    Def {
        off: usize,
        id: Ident,
        type_params: Vec<Ident>,
        params: Vec<Param>,
        ret: Option<Expr>,
        body: Vec<Stmt>,
    },
    Load {
        off: usize,
        module: StrLit,
        bindings: Vec<(Ident, Ident)>,
        rparen: usize,
    },
    Return {
        off: usize,
        result: Option<Expr>,
    },
    TypeAlias {
        off: usize,
        id: Ident,
        params: Vec<Ident>,
        definition: Expr,
    },
    Var {
        id: Ident,
        ty: Expr,
        docs: Option<Docs>,
    },
}

impl Stmt {
    pub fn start(&self) -> usize {
        match self {
            Stmt::Assign { lhs, .. } => lhs.start(),
            Stmt::Expr(e) => e.start(),
            Stmt::Flow { off, .. }
            | Stmt::For { off, .. }
            | Stmt::If { off, .. }
            | Stmt::Def { off, .. }
            | Stmt::Load { off, .. }
            | Stmt::Return { off, .. }
            | Stmt::TypeAlias { off, .. } => *off,
            Stmt::Var { id, .. } => id.start(),
        }
    }

    pub fn end(&self) -> usize {
        match self {
            Stmt::Assign { rhs, .. } => rhs.end(),
            Stmt::Expr(e) => e.end(),
            Stmt::Flow { kind, off } => {
                off + match *kind {
                    "BREAK" => 5,
                    "CONTINUE" => 8,
                    _ => 4, // pass
                }
            }
            Stmt::For {
                collection, body, ..
            } => body.last().map_or(collection.end(), Stmt::end),
            Stmt::If {
                cond, then, other, ..
            } => {
                let body = other.as_ref().unwrap_or(then);
                body.last().map_or(cond.end(), Stmt::end)
            }
            Stmt::Def { id, body, .. } => body.last().map_or(id.end(), Stmt::end),
            Stmt::Load { rparen, .. } => rparen + 1,
            Stmt::Return { off, result } => result.as_ref().map_or(off + 6, Expr::end),
            Stmt::TypeAlias { definition, .. } => definition.end(),
            Stmt::Var { ty, .. } => ty.end(),
        }
    }
}

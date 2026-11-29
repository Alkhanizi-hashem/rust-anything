//! Starlark's static types (`net.starlark.java.syntax.Types`, `StarlarkType`, `TypeConstructor`).
//!
//! A type is a value: two types are equal when the Java `AutoValue` classes would be (the same class
//! and equal fields; `list[int]` and the list rvalue `list[int]` are different types). Where the Java
//! code throws (`checkElementIndex` on a parameter index, `checkArgument` on a malformed callable),
//! the functions return `Err(Exc)` with the exception's class and message.

use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A Java exception: its simple class name and message.
#[derive(Debug, Clone)]
pub struct Exc {
    pub class: &'static str,
    pub message: String,
}

pub type R<T> = Result<T, Exc>;

pub fn illegal_argument(message: String) -> Exc {
    Exc {
        class: "IllegalArgumentException",
        message,
    }
}

/// Guava's `checkElementIndex(index, size)`.
pub fn check_element_index(index: i64, size: usize) -> R<()> {
    if index < 0 {
        Err(Exc {
            class: "IndexOutOfBoundsException",
            message: format!("index ({index}) must not be negative"),
        })
    } else if index >= size as i64 {
        Err(Exc {
            class: "IndexOutOfBoundsException",
            message: format!("index ({index}) must be less than size ({size})"),
        })
    } else {
        Ok(())
    }
}

/// The fields `TypeContext` gives to the built-in types; `None` is Java's `null`.
pub trait Context {
    fn str_field(&self, name: &str) -> Option<Ty>;
    fn list_field(&self, name: &str) -> Option<Ty>;
    fn dict_field(&self, name: &str) -> Option<Ty>;
    fn set_field(&self, name: &str) -> Option<Ty>;
}

/// A type. Cloning shares the value.
#[derive(Clone)]
pub struct Ty(pub Rc<K>);

impl PartialEq for Ty {
    fn eq(&self, other: &Ty) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}
impl Eq for Ty {}
impl Hash for Ty {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// The elements of a union: a set (equal when the elements are, in any order) kept in the order
/// `union` sorted them.
#[derive(Clone)]
pub struct USet(pub Vec<Ty>);

impl PartialEq for USet {
    fn eq(&self, other: &USet) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|t| other.0.contains(t))
    }
}
impl Eq for USet {}
impl Hash for USet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Order-independent, like `ImmutableSet.hashCode`.
        let mut sum = 0u64;
        for t in &self.0 {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            t.hash(&mut h);
            sum = sum.wrapping_add(h.finish());
        }
        state.write_u64(sum);
    }
}

/// A callable whose parameters have names (`GeneralCallableType`).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct General {
    pub names: Vec<String>,
    /// `None` when every parameter is `Any`.
    pub types: Option<Vec<Ty>>,
    pub posonly: usize,
    pub pos: usize,
    /// The indices of the mandatory parameters, ascending.
    pub mandatory: Vec<usize>,
    pub varargs: Option<Ty>,
    pub kwargs: Option<Ty>,
    pub ret: Ty,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum K {
    Any,
    Object,
    Never,
    None,
    Bool,
    Int,
    Float,
    Str,
    TypeT,
    AnyCallable,
    List(Ty),
    ListR(Ty),
    Dict(Ty, Ty),
    DictR(Ty, Ty),
    Set(Ty),
    Tuple(Vec<Ty>),
    HTuple(Ty),
    Coll(Ty),
    Seq(Ty),
    Map(Ty, Ty),
    Union(USet),
    Struct {
        /// Sorted by name.
        fields: Vec<(String, Ty)>,
        partial: bool,
    },
    General(Box<General>),
    Simple {
        params: Vec<Ty>,
        varargs_and_kwargs: bool,
        ret: Ty,
    },
}

/// Compares as Java strings do: by UTF-16 code unit.
pub fn cmp16(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// A type or a Java type-level object that is not a type (`TypeConstructor.Term`).
#[derive(Clone)]
pub enum Term {
    Ty(Ty),
    Ellipsis,
    EmptyTuple,
    List(Vec<Term>),
    Dict(Vec<(String, Term)>),
    /// A type parameter of a generic alias (`TypeVariable`).
    Variable {
        name: String,
        index: usize,
    },
    /// A constructor applied to terms some of which are open (`DecomposedTypeApplication`).
    App(Rc<Ctor>, Vec<Term>),
    /// A union of terms some of which are open (`DecomposedUnion`).
    Union(Box<Term>, Box<Term>),
}

/// A type constructor (`TypeConstructor`): the builtin ones, an alias without parameters, a generic alias.
pub enum Ctor {
    Builtin(String),
    Wrap(String, Ty),
    Composite {
        name: String,
        arity: usize,
        root: Term,
    },
}

impl Ctor {
    /// `createStarlarkType(args)`.
    pub fn create(&self, args: &[Term]) -> Result<Ty, Failure> {
        match self {
            Ctor::Builtin(name) => create_type(name, args),
            Ctor::Wrap(name, t) => wrap_type(name, t.clone(), args),
            Ctor::Composite { name, arity, root } => {
                let args: Vec<Term> = if args.is_empty() && *arity != 0 {
                    vec![Term::Ty(any()); *arity]
                } else {
                    args.to_vec()
                };
                if args.len() != *arity {
                    return Err(Failure(format!(
                        "{name}[] accepts exactly {arity} argument{} but got {}",
                        if *arity == 1 { "" } else { "s" },
                        args.len()
                    )));
                }
                let values = to_starlark_types(name, &args)?;
                match root.evaluate(&values)? {
                    Term::Ty(t) => Ok(t),
                    other => Err(Failure(format!("cannot evaluate {}", other.repr()))),
                }
            }
        }
    }
}

impl Term {
    pub fn repr(&self) -> String {
        match self {
            Term::Ty(t) => t.repr(),
            Term::Ellipsis => "...".into(),
            Term::EmptyTuple => "()".into(),
            Term::List(terms) => format!(
                "[{}]",
                terms.iter().map(Term::repr).collect::<Vec<_>>().join(", ")
            ),
            Term::Dict(map) => {
                let mut buf = String::new();
                print_dict(&mut buf, map.iter().map(|(k, v)| (k.as_str(), v.repr())));
                buf
            }
            Term::Variable { name, .. } => name.clone(),
            Term::App(c, args) => {
                // Java prints the constructor with `Object.toString`, which has no stable text.
                let name = match &**c {
                    Ctor::Builtin(n) | Ctor::Wrap(n, _) | Ctor::Composite { name: n, .. } => n,
                };
                if args.is_empty() {
                    name.clone()
                } else {
                    format!(
                        "{name}[{}]",
                        args.iter().map(Term::repr).collect::<Vec<_>>().join(", ")
                    )
                }
            }
            Term::Union(x, y) => format!("{} | {}", x.repr(), y.repr()),
        }
    }

    /// `isOpen`: mentions a type parameter.
    pub fn is_open(&self) -> bool {
        match self {
            Term::Ty(_) | Term::Ellipsis | Term::EmptyTuple => false,
            Term::List(terms) => terms.iter().any(Term::is_open),
            Term::Dict(map) => map.iter().any(|(_, v)| v.is_open()),
            Term::Variable { .. } => true,
            Term::App(_, args) => args.iter().any(Term::is_open),
            Term::Union(x, y) => x.is_open() || y.is_open(),
        }
    }

    /// `isOrEvaluatesToStarlarkType`.
    pub fn is_or_evaluates_to_type(&self) -> bool {
        matches!(
            self,
            Term::Ty(_) | Term::Variable { .. } | Term::App(..) | Term::Union(..)
        )
    }

    /// `evaluate(values)`: replaces the type parameters.
    pub fn evaluate(&self, values: &[Ty]) -> Result<Term, Failure> {
        match self {
            Term::List(terms) if self.is_open() => Ok(Term::List(
                terms
                    .iter()
                    .map(|t| t.evaluate(values))
                    .collect::<Result<_, _>>()?,
            )),
            Term::Dict(map) if self.is_open() => Ok(Term::Dict(
                map.iter()
                    .map(|(k, v)| Ok((k.clone(), v.evaluate(values)?)))
                    .collect::<Result<_, Failure>>()?,
            )),
            Term::Variable { index, .. } => Ok(Term::Ty(values[*index].clone())),
            Term::App(c, args) => {
                let evaluated: Vec<Term> = args
                    .iter()
                    .map(|a| a.evaluate(values))
                    .collect::<Result<_, _>>()?;
                Ok(Term::Ty(c.create(&evaluated)?))
            }
            Term::Union(x, y) => {
                let (Term::Ty(a), Term::Ty(b)) = (x.evaluate(values)?, y.evaluate(values)?) else {
                    return Err(Failure("cannot evaluate a union".into()));
                };
                Ok(Term::Ty(union(&[a, b])))
            }
            _ => Ok(self.clone()),
        }
    }
}

/// `TypeConstructor.Term.TypeDict.print`.
fn print_dict<'a>(buf: &mut String, entries: impl Iterator<Item = (&'a str, String)>) {
    buf.push('{');
    let mut first = true;
    for (key, value) in entries {
        if !first {
            buf.push_str(", ");
        }
        print_string_literal(buf, key);
        buf.push_str(": ");
        buf.push_str(&value);
        first = false;
    }
    buf.push('}');
}

/// `NodePrinter.printStringLiteral`.
pub fn print_string_literal(buf: &mut String, value: &str) {
    buf.push('"');
    for c in value.chars() {
        match c {
            '"' => buf.push_str("\\\""),
            '\\' => buf.push_str("\\\\"),
            '\r' => buf.push_str("\\r"),
            '\n' => buf.push_str("\\n"),
            '\t' => buf.push_str("\\t"),
            c if (c as u32) < 32 => buf.push_str(&format!("\\x{:02x}", c as u32)),
            c => buf.push(c),
        }
    }
    buf.push('"');
}

pub const TYPE_UNIVERSE: [&str; 17] = [
    "Any",
    "object",
    "Never",
    "None",
    "bool",
    "int",
    "float",
    "str",
    "list",
    "dict",
    "set",
    "tuple",
    "Collection",
    "Sequence",
    "Mapping",
    "Callable",
    "Type",
];

// ---------------------------------------------------------------- constructors of types

impl Ty {
    pub fn new(k: K) -> Ty {
        Ty(Rc::new(k))
    }
}

pub fn any() -> Ty {
    Ty::new(K::Any)
}
pub fn object() -> Ty {
    Ty::new(K::Object)
}
pub fn never() -> Ty {
    Ty::new(K::Never)
}
pub fn none() -> Ty {
    Ty::new(K::None)
}
pub fn bool_() -> Ty {
    Ty::new(K::Bool)
}
pub fn int() -> Ty {
    Ty::new(K::Int)
}
pub fn float() -> Ty {
    Ty::new(K::Float)
}
pub fn str_() -> Ty {
    Ty::new(K::Str)
}
pub fn type_() -> Ty {
    Ty::new(K::TypeT)
}
pub fn any_callable() -> Ty {
    Ty::new(K::AnyCallable)
}
pub fn list(e: Ty) -> Ty {
    Ty::new(K::List(e))
}
pub fn list_rvalue(e: Ty) -> Ty {
    Ty::new(K::ListR(e))
}
pub fn dict(k: Ty, v: Ty) -> Ty {
    Ty::new(K::Dict(k, v))
}
pub fn dict_rvalue(k: Ty, v: Ty) -> Ty {
    Ty::new(K::DictR(k, v))
}
pub fn set(e: Ty) -> Ty {
    Ty::new(K::Set(e))
}
pub fn tuple(elems: Vec<Ty>) -> Ty {
    Ty::new(K::Tuple(elems))
}
pub fn homogeneous_tuple(e: Ty) -> Ty {
    Ty::new(K::HTuple(e))
}
pub fn collection(e: Ty) -> Ty {
    Ty::new(K::Coll(e))
}
pub fn sequence(e: Ty) -> Ty {
    Ty::new(K::Seq(e))
}
pub fn mapping(k: Ty, v: Ty) -> Ty {
    Ty::new(K::Map(k, v))
}
/// `Types.NUMERIC`.
pub fn numeric() -> Ty {
    union(&[int(), float()])
}
pub fn empty_tuple() -> Ty {
    tuple(vec![])
}
pub fn any_struct() -> Ty {
    partial_struct(vec![])
}
pub fn homogeneous_tuple_of_any() -> Ty {
    homogeneous_tuple(any())
}
pub fn collection_of_any() -> Ty {
    collection(any())
}

fn sorted_fields(mut fields: Vec<(String, Ty)>) -> Vec<(String, Ty)> {
    fields.sort_by(|a, b| cmp16(&a.0, &b.0));
    fields
}

pub fn partial_struct(fields: Vec<(String, Ty)>) -> Ty {
    Ty::new(K::Struct {
        fields: sorted_fields(fields),
        partial: true,
    })
}
pub fn struct_(fields: Vec<(String, Ty)>) -> Ty {
    Ty::new(K::Struct {
        fields: sorted_fields(fields),
        partial: false,
    })
}

pub fn simple_callable(params: Vec<Ty>, varargs_and_kwargs: bool, ret: Ty) -> R<Ty> {
    if varargs_and_kwargs && !params.is_empty() {
        return Err(illegal_argument(
            "If hasVarargsAndKwargs is true, parameterTypes must be empty".into(),
        ));
    }
    Ok(Ty::new(K::Simple {
        params,
        varargs_and_kwargs,
        ret,
    }))
}

/// `Types.generalCallable` with the names of the mandatory parameters.
#[allow(clippy::too_many_arguments)]
pub fn general_callable(
    names: Vec<String>,
    types: Vec<Ty>,
    posonly: i64,
    pos: i64,
    mandatory_names: &[String],
    varargs: Option<Ty>,
    kwargs: Option<Ty>,
    ret: Ty,
) -> R<Ty> {
    if names.len() != types.len() {
        return Err(illegal_argument(format!(
            "{} != {}",
            names.len(),
            types.len()
        )));
    }
    let any_t = any();
    let types_if_non_any = if types.iter().all(|t| *t == any_t) {
        None
    } else {
        Some(types)
    };
    let mandatory = (0..names.len())
        .filter(|&i| mandatory_names.contains(&names[i]))
        .collect();
    general_callable_with(
        names,
        types_if_non_any,
        posonly,
        pos,
        mandatory,
        varargs,
        kwargs,
        ret,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn general_callable_with(
    names: Vec<String>,
    types: Option<Vec<Ty>>,
    posonly: i64,
    pos: i64,
    mandatory: Vec<usize>,
    varargs: Option<Ty>,
    kwargs: Option<Ty>,
    ret: Ty,
) -> R<Ty> {
    if posonly > pos {
        return Err(illegal_argument(format!(
            "numPositionalOnlyParameters ({posonly}) > numPositionalParameters ({pos})"
        )));
    }
    if pos > names.len() as i64 {
        return Err(illegal_argument(format!(
            "numPositionalParameters ({pos}) > numParameters ({})",
            names.len()
        )));
    }
    Ok(Ty::new(K::General(Box::new(General {
        names,
        types,
        posonly: posonly as usize,
        pos: pos as usize,
        mandatory,
        varargs,
        kwargs,
        ret,
    }))))
}

/// `Types.union(Collection)`.
pub fn union(types: &[Ty]) -> Ty {
    if types.len() == 1 {
        return types[0].clone();
    }
    let mut flat: Vec<Ty> = Vec::with_capacity(types.len());
    for t in types {
        match &*t.0 {
            K::Object => return object(),
            K::Union(u) => flat.extend(u.0.iter().cloned()),
            K::Never => {}
            _ => flat.push(t.clone()),
        }
    }
    flat.sort_by(union_order);
    let mut subtypes: Vec<Ty> = Vec::with_capacity(flat.len());
    for t in flat {
        if !subtypes.contains(&t) {
            subtypes.push(t);
        }
    }
    match subtypes.len() {
        0 => never(),
        1 => subtypes.remove(0),
        _ => Ty::new(K::Union(USet(subtypes))),
    }
}

/// `UNION_ELEMENT_COMPARATOR`: `None` last, then by the name of the Java class, then by `typeRepr`.
fn union_order(a: &Ty, b: &Ty) -> std::cmp::Ordering {
    let key = |t: &Ty| matches!(&*t.0, K::None);
    key(a)
        .cmp(&key(b))
        .then_with(|| cmp16(a.class_name(), b.class_name()))
        .then_with(|| cmp16(&a.repr(), &b.repr()))
}

/// `Types.unfoldUnion`.
pub fn unfold_union(t: &Ty) -> Vec<Ty> {
    match &*t.0 {
        K::Union(u) => u.0.clone(),
        _ => vec![t.clone()],
    }
}

/// `Types.isCollection`.
pub fn is_collection(t: &Ty, ctx: &dyn Context) -> R<bool> {
    assignable_from(&collection_of_any(), t, ctx)
}

// ---------------------------------------------------------------- StarlarkType

/// `StarlarkType.assignableFrom`.
pub fn assignable_from(t1: &Ty, t2: &Ty, ctx: &dyn Context) -> R<bool> {
    if matches!(&*t1.0, K::Any) || matches!(&*t2.0, K::Any) {
        return Ok(true);
    }
    if matches!(&*t1.0, K::Object) {
        return Ok(true);
    }
    if matches!(&*t2.0, K::Never) {
        return Ok(true);
    }
    if t1 == t2 {
        return Ok(true);
    }
    if t1.assignable_from_hook(t2, ctx)? {
        return Ok(true);
    }
    if let K::Union(u2) = &*t2.0 {
        for sub2 in &u2.0 {
            if !assignable_from(t1, sub2, ctx)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if let K::Union(u1) = &*t1.0 {
        for sub1 in &u1.0 {
            if assignable_from(sub1, t2, ctx)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    for super2 in t2.supertypes(ctx) {
        if assignable_from(t1, &super2, ctx)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn consistent_equals(t1: &Ty, t2: &Ty, ctx: &dyn Context) -> R<bool> {
    Ok(assignable_from(t1, t2, ctx)? && assignable_from(t2, t1, ctx)?)
}

/// `StarlarkType.inferBinaryOperator(lhs, operator, rhs)`.
pub fn infer_binary_operator(lhs: &Ty, op: &str, rhs: &Ty) -> Option<Ty> {
    lhs.infer_binary(op, rhs, true)
        .or_else(|| rhs.infer_binary(op, lhs, false))
}

/// `StarlarkType.comparable`.
pub fn comparable(x: &Ty, y: &Ty, ctx: &dyn Context) -> R<bool> {
    Ok(x.is_comparable(y, ctx)? || y.is_comparable(x, ctx)?)
}

fn is_numeric_member(t: &Ty) -> bool {
    matches!(&*t.0, K::Int | K::Float)
}

impl Ty {
    pub fn is(&self, k: &K) -> bool {
        *self.0 == *k
    }

    /// The name of the Java class, without the package.
    pub fn class_name(&self) -> &'static str {
        match &*self.0 {
            K::Any => "Types$AnyType",
            K::Object => "Types$ObjectType",
            K::Never => "Types$NeverType",
            K::None => "Types$NoneType",
            K::Bool => "Types$BoolType",
            K::Int => "Types$IntType",
            K::Float => "Types$FloatType",
            K::Str => "Types$StrType",
            K::TypeT => "Types$TypeType",
            K::AnyCallable => "Types$AnyCallableType",
            K::List(_) => "AutoValue_Types_ListType",
            K::ListR(_) => "AutoValue_Types_ListRvalueType",
            K::Dict(..) => "AutoValue_Types_DictType",
            K::DictR(..) => "AutoValue_Types_DictRvalueType",
            K::Set(_) => "AutoValue_Types_SetType",
            K::Tuple(_) => "AutoValue_Types_FixedLengthTupleType",
            K::HTuple(_) => "AutoValue_Types_HomogeneousTupleType",
            K::Coll(_) => "AutoValue_Types_CollectionType",
            K::Seq(_) => "AutoValue_Types_SequenceType",
            K::Map(..) => "AutoValue_Types_MappingType",
            K::Union(_) => "AutoValue_Types_UnionType",
            K::Struct { .. } => "AutoValue_Types_StructType",
            K::General(_) => "AutoValue_Types_GeneralCallableType",
            K::Simple { .. } => "AutoValue_Types_SimpleCallableType",
        }
    }

    /// `typeRepr()`.
    pub fn repr(&self) -> String {
        match &*self.0 {
            K::Any => "Any".into(),
            K::Object => "object".into(),
            K::Never => "Never".into(),
            K::None => "None".into(),
            K::Bool => "bool".into(),
            K::Int => "int".into(),
            K::Float => "float".into(),
            K::Str => "str".into(),
            K::TypeT => "Type".into(),
            K::AnyCallable => "Callable".into(),
            K::List(e) | K::ListR(e) => format!("list[{}]", e.repr()),
            K::Dict(k, v) | K::DictR(k, v) => format!("dict[{}, {}]", k.repr(), v.repr()),
            K::Set(e) => format!("set[{}]", e.repr()),
            K::Tuple(elems) => format!(
                "tuple[{}]",
                if elems.is_empty() {
                    "()".to_string()
                } else {
                    elems.iter().map(Ty::repr).collect::<Vec<_>>().join(", ")
                }
            ),
            K::HTuple(e) => format!("tuple[{}, ...]", e.repr()),
            K::Coll(e) => format!("Collection[{}]", e.repr()),
            K::Seq(e) => format!("Sequence[{}]", e.repr()),
            K::Map(k, v) => format!("Mapping[{}, {}]", k.repr(), v.repr()),
            K::Union(u) => u.0.iter().map(Ty::repr).collect::<Vec<_>>().join(" | "),
            K::Struct { fields, partial } => {
                if *self == any_struct() {
                    return "struct".into();
                }
                let mut buf = String::from("struct[");
                print_dict(&mut buf, fields.iter().map(|(k, v)| (k.as_str(), v.repr())));
                if *partial {
                    if !fields.is_empty() {
                        buf.push_str(", ");
                    }
                    buf.push_str("...");
                }
                buf.push(']');
                buf
            }
            K::General(_) => format!("<def {}>", self.signature_string()),
            K::Simple {
                params,
                varargs_and_kwargs,
                ret,
            } => {
                let mut sb = String::from("Callable[");
                if params.is_empty() && *varargs_and_kwargs {
                    sb.push_str("..., ");
                } else {
                    sb.push('[');
                    sb.push_str(&params.iter().map(Ty::repr).collect::<Vec<_>>().join(", "));
                    sb.push_str("], ");
                }
                sb.push_str(&ret.repr());
                sb.push(']');
                sb
            }
        }
    }

    /// The structure of the type with the class of every part (`TypesDump.deep`), which `repr` does
    /// not show: a list and a list rvalue read the same.
    pub fn deep(&self) -> String {
        let join = |ts: &[Ty], sep: &str| ts.iter().map(Ty::deep).collect::<Vec<_>>().join(sep);
        match &*self.0 {
            K::Any => "any".into(),
            K::Object => "object".into(),
            K::Never => "never".into(),
            K::None => "none".into(),
            K::Bool => "bool".into(),
            K::Int => "int".into(),
            K::Float => "float".into(),
            K::Str => "str".into(),
            K::TypeT => "type".into(),
            K::AnyCallable => "anycallable".into(),
            K::List(e) => format!("L({})", e.deep()),
            K::ListR(e) => format!("LR({})", e.deep()),
            K::Dict(k, v) => format!("D({},{})", k.deep(), v.deep()),
            K::DictR(k, v) => format!("DR({},{})", k.deep(), v.deep()),
            K::Set(e) => format!("S({})", e.deep()),
            K::Tuple(elems) => {
                let mut out = String::from("T(");
                for e in elems {
                    out.push_str(&e.deep());
                    out.push(',');
                }
                out.push(')');
                out
            }
            K::HTuple(e) => format!("HT({})", e.deep()),
            K::Coll(e) => format!("C({})", e.deep()),
            K::Seq(e) => format!("Q({})", e.deep()),
            K::Map(k, v) => format!("M({},{})", k.deep(), v.deep()),
            K::Union(u) => format!("U({})", join(&u.0, "|")),
            K::Struct { fields, partial } => format!(
                "{}({})",
                if *partial { "STP" } else { "ST" },
                fields
                    .iter()
                    .map(|(n, t)| format!("{n}:{}", t.deep()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            K::General(g) => {
                let mut out = String::from("G(");
                for i in 0..g.names.len() {
                    out.push_str(&g.names[i]);
                    out.push(if g.mandatory.contains(&i) { '!' } else { '?' });
                    out.push(':');
                    out.push_str(&match &g.types {
                        Some(ts) => ts[i].deep(),
                        None => any().deep(),
                    });
                    out.push(',');
                }
                out.push_str(&format!("{}/{}", g.posonly, g.pos));
                out.push_str(&format!(
                    ";va={}",
                    g.varargs.as_ref().map_or("-".to_string(), Ty::deep)
                ));
                out.push_str(&format!(
                    ";kw={}",
                    g.kwargs.as_ref().map_or("-".to_string(), Ty::deep)
                ));
                out.push_str(&format!(";{})", g.ret.deep()));
                out
            }
            K::Simple {
                params,
                varargs_and_kwargs,
                ret,
            } => {
                let mut out = String::from("SF(");
                for p in params {
                    out.push_str(&p.deep());
                    out.push(',');
                }
                out.push_str(&format!("{varargs_and_kwargs};{})", ret.deep()));
                out
            }
        }
    }

    /// `getSupertypes`.
    pub fn supertypes(&self, _ctx: &dyn Context) -> Vec<Ty> {
        match &*self.0 {
            K::None => vec![type_()],
            K::ListR(e) => vec![list(e.clone()), sequence(e.clone()), collection(e.clone())],
            K::List(e) => vec![sequence(e.clone()), collection(e.clone())],
            K::DictR(k, v) => vec![
                dict(k.clone(), v.clone()),
                mapping(k.clone(), v.clone()),
                collection(k.clone()),
            ],
            K::Dict(k, v) => vec![mapping(k.clone(), v.clone()), collection(k.clone())],
            K::Map(k, _) => vec![collection(k.clone())],
            K::Set(e) => vec![collection(e.clone())],
            K::Tuple(_) => {
                let h = self.to_homogeneous();
                let e = h.element_type();
                vec![h, sequence(e.clone()), collection(e)]
            }
            K::HTuple(e) => vec![sequence(e.clone()), collection(e.clone())],
            K::Seq(e) => vec![collection(e.clone())],
            _ => vec![],
        }
    }

    /// `getElementType` of a collection type.
    pub fn element_type(&self) -> Ty {
        match &*self.0 {
            K::List(e) | K::ListR(e) | K::Set(e) | K::HTuple(e) | K::Coll(e) | K::Seq(e) => {
                e.clone()
            }
            K::Dict(k, _) | K::DictR(k, _) | K::Map(k, _) => k.clone(),
            K::Tuple(elems) => union(elems),
            _ => unreachable!("not a collection type"),
        }
    }

    pub fn is_abstract_collection(&self) -> bool {
        matches!(
            &*self.0,
            K::List(_)
                | K::ListR(_)
                | K::Set(_)
                | K::HTuple(_)
                | K::Coll(_)
                | K::Seq(_)
                | K::Dict(..)
                | K::DictR(..)
                | K::Map(..)
                | K::Tuple(_)
        )
    }

    pub fn is_abstract_sequence(&self) -> bool {
        matches!(
            &*self.0,
            K::List(_) | K::ListR(_) | K::HTuple(_) | K::Seq(_) | K::Tuple(_)
        )
    }

    pub fn is_abstract_mapping(&self) -> bool {
        matches!(&*self.0, K::Dict(..) | K::DictR(..) | K::Map(..))
    }

    pub fn is_base_list(&self) -> bool {
        matches!(&*self.0, K::List(_) | K::ListR(_))
    }

    pub fn is_base_dict(&self) -> bool {
        matches!(&*self.0, K::Dict(..) | K::DictR(..))
    }

    pub fn is_tuple_type(&self) -> bool {
        matches!(&*self.0, K::Tuple(_) | K::HTuple(_))
    }

    pub fn is_callable_type(&self) -> bool {
        matches!(&*self.0, K::AnyCallable | K::General(_) | K::Simple { .. })
    }

    pub fn key_type(&self) -> Ty {
        match &*self.0 {
            K::Dict(k, _) | K::DictR(k, _) | K::Map(k, _) => k.clone(),
            _ => unreachable!("not a mapping type"),
        }
    }

    pub fn value_type(&self) -> Ty {
        match &*self.0 {
            K::Dict(_, v) | K::DictR(_, v) | K::Map(_, v) => v.clone(),
            _ => unreachable!("not a mapping type"),
        }
    }

    /// `isRvalueAssignableTo` of an `AbstractCollectionType`.
    fn is_rvalue_assignable_to(&self, that: &Ty, ctx: &dyn Context) -> R<bool> {
        match &*self.0 {
            K::ListR(e) => {
                if matches!(&*that.0, K::List(_) | K::ListR(_) | K::Seq(_) | K::Coll(_)) {
                    assignable_from(&that.element_type(), e, ctx)
                } else {
                    Ok(false)
                }
            }
            K::Dict(..) | K::DictR(..) | K::Map(..) => {
                if that.is_abstract_mapping() {
                    self.is_mapping_rvalue_assignable_to(that, ctx)
                } else {
                    Ok(false)
                }
            }
            _ => Ok(false),
        }
    }

    fn is_mapping_rvalue_assignable_to(&self, that: &Ty, ctx: &dyn Context) -> R<bool> {
        match &*self.0 {
            K::DictR(k, v) => {
                if matches!(&*that.0, K::Dict(..) | K::DictR(..) | K::Map(..)) {
                    Ok(assignable_from(&that.key_type(), k, ctx)?
                        && assignable_from(&that.value_type(), v, ctx)?)
                } else {
                    Ok(false)
                }
            }
            _ => Ok(false),
        }
    }

    /// `assignableFromHook`.
    pub fn assignable_from_hook(&self, t: &Ty, ctx: &dyn Context) -> R<bool> {
        match &*self.0 {
            K::List(e) | K::ListR(e) | K::Set(e) => {
                // AbstractCollectionType
                if t.is_abstract_collection() {
                    if t.is_rvalue_assignable_to(self, ctx)? {
                        return Ok(true);
                    }
                    if self.class_name() == t.class_name() {
                        return consistent_equals(e, &t.element_type(), ctx);
                    }
                }
                Ok(false)
            }
            K::Coll(e) => {
                if t.is_abstract_collection() {
                    if t.is_rvalue_assignable_to(self, ctx)? {
                        return Ok(true);
                    }
                    return match &*t.0 {
                        K::Coll(te) => assignable_from(e, te, ctx),
                        _ => Ok(false),
                    };
                }
                Ok(false)
            }
            K::Seq(e) => {
                if t.is_abstract_sequence() {
                    if t.is_rvalue_assignable_to(self, ctx)? {
                        return Ok(true);
                    }
                    return match &*t.0 {
                        K::Seq(te) => assignable_from(e, te, ctx),
                        _ => Ok(false),
                    };
                }
                Ok(false)
            }
            K::Tuple(elems) => {
                let K::Tuple(that) = &*t.0 else {
                    return Ok(false);
                };
                if elems.len() != that.len() {
                    return Ok(false);
                }
                for (a, b) in elems.iter().zip(that) {
                    if !assignable_from(a, b, ctx)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            K::HTuple(e) => match &*t.0 {
                K::HTuple(te) => assignable_from(e, te, ctx),
                _ => Ok(false),
            },
            K::Dict(k, v) | K::DictR(k, v) => {
                if t.is_abstract_mapping() {
                    if t.is_mapping_rvalue_assignable_to(self, ctx)? {
                        return Ok(true);
                    }
                    if self.class_name() == t.class_name() {
                        return Ok(consistent_equals(k, &t.key_type(), ctx)?
                            && consistent_equals(v, &t.value_type(), ctx)?);
                    }
                }
                Ok(false)
            }
            K::Map(k, v) => {
                if t.is_abstract_mapping() {
                    if t.is_mapping_rvalue_assignable_to(self, ctx)? {
                        return Ok(true);
                    }
                    return match &*t.0 {
                        K::Map(tk, tv) => {
                            Ok(consistent_equals(k, tk, ctx)? && assignable_from(v, tv, ctx)?)
                        }
                        _ => Ok(false),
                    };
                }
                Ok(false)
            }
            K::Struct { fields, .. } => {
                if let K::Struct { .. } = &*t.0 {
                    for (name, field1) in fields {
                        match t.struct_field(name) {
                            Some(field2) => {
                                if !assignable_from(field1, &field2, ctx)? {
                                    return Ok(false);
                                }
                            }
                            None => return Ok(false),
                        }
                    }
                    return Ok(true);
                }
                Ok(false)
            }
            K::AnyCallable | K::General(_) | K::Simple { .. } => self.callable_hook(t, ctx),
            _ => Ok(*self == *t),
        }
    }

    /// `StructType.getField(name)`.
    pub fn struct_field(&self, name: &str) -> Option<Ty> {
        match &*self.0 {
            K::Struct { fields, partial } => {
                for (n, t) in fields {
                    if n == name {
                        return Some(t.clone());
                    }
                }
                if *partial { Some(any()) } else { None }
            }
            _ => None,
        }
    }

    /// `getField(name, context)`.
    pub fn get_field(&self, name: &str, ctx: &dyn Context) -> Option<Ty> {
        match &*self.0 {
            K::Any => Some(any()),
            K::Never => Some(never()),
            K::Str => ctx.str_field(name),
            K::List(_) | K::ListR(_) => ctx.list_field(name),
            K::Dict(..) | K::DictR(..) => ctx.dict_field(name),
            K::Set(_) => ctx.set_field(name),
            K::Struct { .. } => self.struct_field(name),
            K::Union(u) => {
                let mut result = Vec::with_capacity(u.0.len());
                for t in &u.0 {
                    result.push(t.get_field(name, ctx)?);
                }
                Some(union(&result))
            }
            _ => None,
        }
    }

    pub fn to_lvalue(&self) -> Ty {
        match &*self.0 {
            K::Union(u) => {
                let mut seen: Vec<Ty> = Vec::new();
                for t in &u.0 {
                    let l = t.to_lvalue();
                    if !seen.contains(&l) {
                        seen.push(l);
                    }
                }
                union(&seen)
            }
            K::List(e) | K::ListR(e) => list(e.to_lvalue()),
            K::Dict(k, v) | K::DictR(k, v) => dict(k.to_lvalue(), v.to_lvalue()),
            K::Set(e) => set(e.to_lvalue()),
            K::Tuple(elems) => tuple(elems.iter().map(Ty::to_lvalue).collect()),
            K::HTuple(e) => homogeneous_tuple(e.to_lvalue()),
            K::Coll(e) => collection(e.to_lvalue()),
            K::Seq(e) => sequence(e.to_lvalue()),
            K::Map(k, v) => mapping(k.to_lvalue(), v.to_lvalue()),
            K::Struct { fields, partial } => {
                let f = fields
                    .iter()
                    .map(|(n, t)| (n.clone(), t.to_lvalue()))
                    .collect();
                if *partial {
                    partial_struct(f)
                } else {
                    struct_(f)
                }
            }
            _ => self.clone(),
        }
    }

    pub fn to_rvalue(&self) -> Ty {
        match &*self.0 {
            K::List(e) => list_rvalue(e.clone()),
            K::Dict(k, v) => dict_rvalue(k.clone(), v.clone()),
            _ => self.clone(),
        }
    }

    /// `inferBinaryOperator(operator, that, thisLeft)`; `operator` is a `TokenKind` name.
    pub fn infer_binary(&self, op: &str, that: &Ty, this_left: bool) -> Option<Ty> {
        match &*self.0 {
            K::Any => match op {
                "IN" | "NOT_IN" => {
                    if this_left {
                        None
                    } else {
                        Some(bool_())
                    }
                }
                _ => Some(any()),
            },
            K::Int => match op {
                "PLUS" | "MINUS" | "PERCENT" | "SLASH_SLASH" | "STAR" => {
                    is_numeric_member(that).then(|| that.clone())
                }
                "SLASH" => is_numeric_member(that).then(float),
                "AMPERSAND" | "CARET" | "GREATER_GREATER" | "LESS_LESS" | "PIPE" => {
                    matches!(&*that.0, K::Int).then(int)
                }
                _ => None,
            },
            K::Float => match op {
                "PLUS" | "MINUS" | "PERCENT" | "SLASH" | "SLASH_SLASH" | "STAR" => {
                    is_numeric_member(that).then(float)
                }
                _ => None,
            },
            K::Str => match op {
                "PLUS" => matches!(&*that.0, K::Str).then(str_),
                "PERCENT" => this_left.then(str_),
                "STAR" => matches!(&*that.0, K::Int).then(str_),
                "IN" | "NOT_IN" => (!this_left && matches!(&*that.0, K::Str | K::Any)).then(bool_),
                _ => None,
            },
            K::List(e) | K::ListR(e) => match op {
                "PLUS" => {
                    if that.is_base_list() {
                        Some(list_rvalue(union(&[e.clone(), that.element_type()])))
                    } else {
                        None
                    }
                }
                "STAR" => matches!(&*that.0, K::Int).then(|| self.to_rvalue()),
                _ => collection_in(op, this_left),
            },
            K::Set(e) => match op {
                "AMPERSAND" | "MINUS" => matches!(&*that.0, K::Set(_)).then(|| self.clone()),
                "CARET" | "PIPE" => match &*that.0 {
                    K::Set(te) => Some(set(union(&[e.clone(), te.clone()]))),
                    _ => None,
                },
                _ => collection_in(op, this_left),
            },
            K::Tuple(_) | K::HTuple(_) => match op {
                "PLUS" => {
                    if that.is_tuple_type() {
                        Some(self.concatenate(that))
                    } else {
                        None
                    }
                }
                "STAR" => None,
                _ => collection_in(op, this_left),
            },
            K::Dict(k, v) | K::DictR(k, v) | K::Map(k, v) => match op {
                "PIPE" => {
                    if that.is_abstract_mapping() {
                        Some(dict_rvalue(
                            union(&[k.clone(), that.key_type()]),
                            union(&[v.clone(), that.value_type()]),
                        ))
                    } else {
                        None
                    }
                }
                _ => collection_in(op, this_left),
            },
            K::Coll(_) | K::Seq(_) => collection_in(op, this_left),
            _ => None,
        }
    }

    /// `isComparable(that)`.
    pub fn is_comparable(&self, that: &Ty, ctx: &dyn Context) -> R<bool> {
        match &*self.0 {
            K::Any => Ok(matches!(&*that.0, K::Any)),
            K::Never => Ok(true),
            K::Bool => assignable_from(&bool_(), that, ctx),
            K::Int | K::Float => assignable_from(&numeric(), that, ctx),
            K::Str => Ok(matches!(&*that.0, K::Str | K::Any)),
            K::Union(u) => {
                for t in &u.0 {
                    if !comparable(t, that, ctx)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            K::List(e) | K::ListR(e) => {
                if matches!(&*that.0, K::Any) {
                    Ok(true)
                } else if that.is_base_list() {
                    comparable(e, &that.element_type(), ctx)
                } else {
                    Ok(false)
                }
            }
            K::Tuple(elems) => {
                if matches!(&*that.0, K::Any) {
                    Ok(true)
                } else if let K::Tuple(that_elems) = &*that.0 {
                    let common = elems.len().min(that_elems.len());
                    for i in 0..common {
                        if !comparable(&elems[i], &that_elems[i], ctx)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            K::HTuple(e) => {
                if matches!(&*that.0, K::Any) {
                    Ok(true)
                } else if that.is_tuple_type() {
                    comparable(e, &that.to_homogeneous().element_type(), ctx)
                } else {
                    Ok(false)
                }
            }
            _ => Ok(false),
        }
    }

    pub fn has_set_index(&self) -> bool {
        match &*self.0 {
            K::Any | K::Never => true,
            K::List(_) | K::ListR(_) | K::Dict(..) | K::DictR(..) => true,
            K::Union(u) => u.0.iter().all(Ty::has_set_index),
            _ => false,
        }
    }

    pub fn has_set_field(&self) -> bool {
        match &*self.0 {
            K::Any | K::Never => true,
            K::Union(u) => u.0.iter().all(Ty::has_set_field),
            _ => false,
        }
    }

    // ------------------------------------------------------------ tuples

    /// `TupleType.toHomogeneous`.
    pub fn to_homogeneous(&self) -> Ty {
        match &*self.0 {
            K::Tuple(elems) => homogeneous_tuple(union(elems)),
            K::HTuple(_) => self.clone(),
            _ => unreachable!("not a tuple type"),
        }
    }

    /// `TupleType.concatenate`.
    pub fn concatenate(&self, rhs: &Ty) -> Ty {
        match (&*self.0, &*rhs.0) {
            (K::Tuple(a), K::Tuple(b)) => {
                let mut all = a.clone();
                all.extend(b.iter().cloned());
                tuple(all)
            }
            (K::Tuple(_), _) => self.to_homogeneous().concatenate(rhs),
            (K::HTuple(a), K::HTuple(b)) => homogeneous_tuple(union(&[a.clone(), b.clone()])),
            (K::HTuple(_), _) => self.concatenate(&rhs.to_homogeneous()),
            _ => unreachable!("not a tuple type"),
        }
    }

    /// `TupleType.repeat`.
    pub fn repeat(&self, times: i64) -> Ty {
        match &*self.0 {
            K::Tuple(elems) => {
                let mut all = Vec::new();
                for _ in 0..times.max(0) {
                    all.extend(elems.iter().cloned());
                }
                tuple(all)
            }
            K::HTuple(_) => {
                if times > 0 {
                    self.clone()
                } else {
                    empty_tuple()
                }
            }
            _ => unreachable!("not a tuple type"),
        }
    }

    // ------------------------------------------------------------ callables

    pub fn param_names(&self) -> Vec<String> {
        match &*self.0 {
            K::General(g) => g.names.clone(),
            K::Simple { params, .. } => (1..=params.len()).map(|i| format!("_{i}")).collect(),
            _ => vec![],
        }
    }

    pub fn num_non_residual(&self) -> usize {
        match &*self.0 {
            K::General(g) => g.names.len(),
            K::Simple { params, .. } => params.len(),
            _ => 0,
        }
    }

    pub fn num_positional_only(&self) -> usize {
        match &*self.0 {
            K::General(g) => g.posonly,
            K::Simple { params, .. } => params.len(),
            _ => 0,
        }
    }

    pub fn num_positional(&self) -> usize {
        match &*self.0 {
            K::General(g) => g.pos,
            K::Simple { params, .. } => params.len(),
            _ => 0,
        }
    }

    pub fn num_mandatory(&self) -> usize {
        match &*self.0 {
            K::General(g) => g.mandatory.len(),
            K::Simple { params, .. } => params.len(),
            _ => 0,
        }
    }

    pub fn param_type(&self, i: i64) -> R<Ty> {
        match &*self.0 {
            K::General(g) => {
                check_element_index(i, g.names.len())?;
                Ok(match &g.types {
                    Some(types) => types[i as usize].clone(),
                    None => any(),
                })
            }
            K::Simple { params, .. } => {
                // `ImmutableList.get`: a one-element list checks the index with Guava, the empty
                // and the longer lists index their array.
                if params.len() == 1 {
                    check_element_index(i, 1)?;
                } else if i < 0 || i >= params.len() as i64 {
                    return Err(Exc {
                        class: "ArrayIndexOutOfBoundsException",
                        message: format!("Index {i} out of bounds for length {}", params.len()),
                    });
                }
                Ok(params[i as usize].clone())
            }
            _ => Err(Exc {
                class: "IndexOutOfBoundsException",
                message: format!("Index out of range: {i}"),
            }),
        }
    }

    pub fn is_mandatory(&self, i: i64) -> R<bool> {
        match &*self.0 {
            K::General(g) => {
                check_element_index(i, g.names.len())?;
                Ok(g.mandatory.contains(&(i as usize)))
            }
            K::Simple { .. } => Ok(true),
            _ => Ok(false),
        }
    }

    pub fn varargs_type(&self) -> Option<Ty> {
        match &*self.0 {
            K::General(g) => g.varargs.clone(),
            K::Simple {
                varargs_and_kwargs, ..
            } => varargs_and_kwargs.then(any),
            K::AnyCallable => Some(any()),
            _ => None,
        }
    }

    pub fn kwargs_type(&self) -> Option<Ty> {
        match &*self.0 {
            K::General(g) => g.kwargs.clone(),
            K::Simple {
                varargs_and_kwargs, ..
            } => varargs_and_kwargs.then(any),
            K::AnyCallable => Some(any()),
            _ => None,
        }
    }

    pub fn return_type(&self) -> Ty {
        match &*self.0 {
            K::General(g) => g.ret.clone(),
            K::Simple { ret, .. } => ret.clone(),
            K::AnyCallable => any(),
            _ => unreachable!("not a callable type"),
        }
    }

    /// `getKeywordParameterIndex`: -1 when there is none.
    pub fn keyword_parameter_index(&self, name: &str) -> i64 {
        let names = self.param_names();
        for (i, n) in names
            .iter()
            .enumerate()
            .take(self.num_non_residual())
            .skip(self.num_positional_only())
        {
            if n == name {
                return i as i64;
            }
        }
        -1
    }

    /// `withReturnType`.
    pub fn with_return_type(&self, ret: Ty) -> R<Ty> {
        match &*self.0 {
            K::General(g) => {
                if ret == g.ret {
                    return Ok(self.clone());
                }
                general_callable_with(
                    g.names.clone(),
                    g.types.clone(),
                    g.posonly as i64,
                    g.pos as i64,
                    g.mandatory.clone(),
                    g.varargs.clone(),
                    g.kwargs.clone(),
                    ret,
                )
            }
            K::Simple {
                params,
                varargs_and_kwargs,
                ..
            } => simple_callable(params.clone(), *varargs_and_kwargs, ret),
            K::AnyCallable => simple_callable(vec![], true, ret),
            _ => unreachable!("not a callable type"),
        }
    }

    /// `toSignatureString`.
    pub fn signature_string(&self) -> String {
        let names = self.param_names();
        let mut params: Vec<String> = Vec::new();
        let mut i = 0;
        let ptype = |i: usize| self.param_type(i as i64).expect("index in range").repr();
        let mand = |i: usize| self.is_mandatory(i as i64).expect("index in range");
        while i < self.num_positional_only() {
            let t = ptype(i);
            params.push(if mand(i) { t } else { format!("[{t}]") });
            i += 1;
        }
        if i > 0 {
            params.push("/".into());
        }
        while i < self.num_positional() {
            let t = ptype(i);
            params.push(if mand(i) {
                format!("{}: {t}", names[i])
            } else {
                format!("{}: [{t}]", names[i])
            });
            i += 1;
        }
        if let Some(va) = self.varargs_type() {
            params.push(format!("*args: {}", va.repr()));
        } else if i < self.num_non_residual() {
            params.push("*".into());
        }
        while i < self.num_non_residual() {
            let t = ptype(i);
            params.push(if mand(i) {
                format!("{}: {t}", names[i])
            } else {
                format!("{}: [{t}]", names[i])
            });
            i += 1;
        }
        if let Some(kw) = self.kwargs_type() {
            params.push(format!("**kwargs: {}", kw.repr()));
        }
        format!("({}) -> {}", params.join(", "), self.return_type().repr())
    }

    /// `CallableType.assignableFromHook`.
    fn callable_hook(&self, t: &Ty, ctx: &dyn Context) -> R<bool> {
        if !t.is_callable_type() {
            return Ok(false);
        }
        let that = t;
        if matches!(&*self.0, K::AnyCallable)
            || matches!(&*that.0, K::AnyCallable)
            || *self == *that
        {
            return Ok(true);
        }
        if !assignable_from(&self.return_type(), &that.return_type(), ctx)? {
            return Ok(false);
        }
        for i in 0..self.num_positional() {
            let this_p = self.param_type(i as i64)?;
            let that_p = if i < that.num_positional() {
                Some(that.param_type(i as i64)?)
            } else {
                that.varargs_type()
            };
            if !null_tolerant_assignable_from(that_p, &this_p, ctx)? {
                return Ok(false);
            }
        }
        if self.num_non_residual() != self.num_positional_only() {
            let names = self.param_names();
            for (i, name) in names
                .iter()
                .enumerate()
                .take(self.num_non_residual())
                .skip(self.num_positional_only())
            {
                let this_p = self.param_type(i as i64)?;
                let idx = that.keyword_parameter_index(name);
                let that_p = if idx >= 0 {
                    Some(that.param_type(idx)?)
                } else {
                    that.kwargs_type()
                };
                if !null_tolerant_assignable_from(that_p, &this_p, ctx)? {
                    return Ok(false);
                }
            }
        }
        if let Some(va) = self.varargs_type()
            && !null_tolerant_assignable_from(that.varargs_type(), &va, ctx)?
        {
            return Ok(false);
        }
        if let Some(kw) = self.kwargs_type()
            && !null_tolerant_assignable_from(that.kwargs_type(), &kw, ctx)?
        {
            return Ok(false);
        }
        let that_names = that.param_names();
        'params: for (i, that_name) in that_names.iter().enumerate().take(that.num_non_residual()) {
            if !that.is_mandatory(i as i64)? {
                continue;
            }
            if i < that.num_positional()
                && i < self.num_positional_only()
                && self.is_mandatory(i as i64)?
            {
                continue 'params;
            }
            if i >= that.num_positional_only() {
                let idx = self.keyword_parameter_index(that_name);
                if self.is_mandatory(idx)? {
                    continue 'params;
                }
            }
            return Ok(false);
        }
        Ok(true)
    }
}

fn collection_in(op: &str, this_left: bool) -> Option<Ty> {
    match op {
        "IN" | "NOT_IN" => (!this_left).then(bool_),
        _ => None,
    }
}

fn null_tolerant_assignable_from(x: Option<Ty>, y: &Ty, ctx: &dyn Context) -> R<bool> {
    match x {
        Some(x) => assignable_from(&x, y, ctx),
        None => Ok(false),
    }
}

/// `Types.toCallableType`.
pub fn to_callable_type(t: &Ty, ctx: &dyn Context) -> Option<Ty> {
    if matches!(&*t.0, K::Any) {
        return Some(any_callable());
    }
    if t.is_callable_type() {
        return Some(t.clone());
    }
    for s in t.supertypes(ctx) {
        if let Some(c) = to_callable_type(&s, ctx) {
            return Some(c);
        }
    }
    None
}

// ---------------------------------------------------------------- type constructors

/// A failure of a type constructor (`TypeConstructor.Failure`).
pub struct Failure(pub String);

/// What `TypeConstructor.createStarlarkType` is for the constructors of `Types.TYPE_UNIVERSE` and the
/// struct constructor.
pub fn create_type(name: &str, args: &[Term]) -> Result<Ty, Failure> {
    match name {
        "Any" => wrap_type(name, any(), args),
        "object" => wrap_type(name, object(), args),
        "Never" => wrap_type(name, never(), args),
        "None" => wrap_type(name, none(), args),
        "bool" => wrap_type(name, bool_(), args),
        "int" => wrap_type(name, int(), args),
        "float" => wrap_type(name, float(), args),
        "str" => wrap_type(name, str_(), args),
        "Type" => wrap_type(name, type_(), args),
        "list" => wrap_unary(name, list, args),
        "set" => wrap_unary(name, set, args),
        "Collection" => wrap_unary(name, collection, args),
        "Sequence" => wrap_unary(name, sequence, args),
        "dict" => wrap_binary(name, dict, args),
        "Mapping" => wrap_binary(name, mapping, args),
        "tuple" => tuple_constructor(args),
        "struct" => struct_constructor(args),
        "Callable" => callable_constructor(args),
        _ => unreachable!("not a constructor: {name}"),
    }
}

fn wrap_type(name: &str, t: Ty, args: &[Term]) -> Result<Ty, Failure> {
    if !args.is_empty() {
        return Err(Failure(format!("'{name}' does not accept arguments")));
    }
    Ok(t)
}

/// `Types.toStarlarkTypes`.
pub fn to_starlark_types(name: &str, args: &[Term]) -> Result<Vec<Ty>, Failure> {
    let mut out = Vec::with_capacity(args.len());
    for arg in args {
        match arg {
            Term::Ty(t) => out.push(t.clone()),
            other => {
                return Err(Failure(format!(
                    "in application to {name}, got '{}', expected a type",
                    other.repr()
                )));
            }
        }
    }
    Ok(out)
}

fn wrap_unary(name: &str, factory: fn(Ty) -> Ty, args: &[Term]) -> Result<Ty, Failure> {
    let types = to_starlark_types(name, args)?;
    match types.len() {
        0 => Ok(factory(any())),
        1 => Ok(factory(types[0].clone())),
        n => Err(Failure(format!(
            "{name}[] accepts exactly 1 argument but got {n}"
        ))),
    }
}

fn wrap_binary(name: &str, factory: fn(Ty, Ty) -> Ty, args: &[Term]) -> Result<Ty, Failure> {
    let types = to_starlark_types(name, args)?;
    match types.len() {
        0 => Ok(factory(any(), any())),
        2 => Ok(factory(types[0].clone(), types[1].clone())),
        n => Err(Failure(format!(
            "{name}[] accepts exactly 2 arguments but got {n}"
        ))),
    }
}

fn tuple_constructor(args: &[Term]) -> Result<Ty, Failure> {
    if args.is_empty() {
        return Ok(homogeneous_tuple_of_any());
    }
    for (i, arg) in args.iter().enumerate() {
        match arg {
            Term::Ellipsis => {
                if i == 1 && args.len() == 2 {
                    let Term::Ty(first) = &args[0] else {
                        unreachable!("the first argument was checked to be a type")
                    };
                    return Ok(homogeneous_tuple(first.clone()));
                }
                return Err(Failure(
                    "in application to tuple, '...' can only appear as the second of exactly 2 arguments, where the first argument is a type".into(),
                ));
            }
            Term::EmptyTuple => {
                if args.len() == 1 {
                    return Ok(empty_tuple());
                }
                return Err(Failure(
                    "in application to tuple, '()' can only appear if it is the only argument"
                        .into(),
                ));
            }
            Term::Ty(_) => {}
            other => {
                return Err(Failure(format!(
                    "in application to tuple, got '{}', expected a type",
                    other.repr()
                )));
            }
        }
    }
    Ok(tuple(to_starlark_types("tuple", args)?))
}

fn struct_constructor(args: &[Term]) -> Result<Ty, Failure> {
    if args.is_empty() {
        return Ok(any_struct());
    }
    if args.len() > 2 {
        return Err(Failure(format!(
            "struct[] accepts at most 2 arguments but got {}",
            args.len()
        )));
    }
    let fields = match &args[0] {
        Term::Dict(map) => {
            let mut fields = Vec::new();
            for (k, v) in map {
                match v {
                    Term::Ty(t) => fields.push((k.clone(), t.clone())),
                    _ => {
                        return Err(Failure(format!(
                            "in application to struct, expected a dict with type values, got '{}'",
                            args[0].repr()
                        )));
                    }
                }
            }
            fields
        }
        other => {
            return Err(Failure(format!(
                "in application to struct, got '{}', expected a dict",
                other.repr()
            )));
        }
    };
    if args.len() == 1 {
        Ok(struct_(fields))
    } else if matches!(&args[1], Term::Ellipsis) {
        Ok(partial_struct(fields))
    } else {
        Err(Failure(format!(
            "in application to struct, got '{}' for optional argument #2, expected '...'",
            args[1].repr()
        )))
    }
}

fn callable_constructor(args: &[Term]) -> Result<Ty, Failure> {
    if args.is_empty() {
        return Ok(any_callable());
    } else if args.len() != 2 {
        return Err(Failure(format!(
            "Callable[] accepts exactly 2 arguments but got {}",
            args.len()
        )));
    }
    let Term::Ty(ret) = &args[1] else {
        return Err(Failure(format!(
            "in application to Callable, got '{}' for argument #2, expected a type",
            args[1].repr()
        )));
    };
    let (varargs_and_kwargs, params) = match &args[0] {
        Term::Ellipsis => (true, vec![]),
        Term::List(terms) => (false, to_starlark_types("Callable", terms)?),
        other => {
            return Err(Failure(format!(
                "in application to Callable, got '{}' for argument #1, expected a list or '...'",
                other.repr()
            )));
        }
    };
    // `varargs_and_kwargs` implies an empty parameter list here.
    simple_callable(params, varargs_and_kwargs, ret.clone()).map_err(|e| Failure(e.message))
}

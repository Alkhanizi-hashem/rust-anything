//! Token types and tokenizer contexts (acorn's `tokTypes` and `tokContexts`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tt {
    Num,
    Regexp,
    String,
    Name,
    PrivateId,
    Eof,
    BracketL,
    BracketR,
    BraceL,
    BraceR,
    ParenL,
    ParenR,
    Comma,
    Semi,
    Colon,
    Dot,
    Question,
    QuestionDot,
    Arrow,
    Template,
    InvalidTemplate,
    Ellipsis,
    BackQuote,
    DollarBraceL,
    Eq,
    Assign,
    IncDec,
    Prefix,
    LogicalOR,
    LogicalAND,
    BitwiseOR,
    BitwiseXOR,
    BitwiseAND,
    Equality,
    Relational,
    BitShift,
    PlusMin,
    Modulo,
    Star,
    Slash,
    StarStar,
    Coalesce,
    Break,
    Case,
    Catch,
    Continue,
    Debugger,
    Default,
    Do,
    Else,
    Finally,
    For,
    Function,
    If,
    Return,
    Switch,
    Throw,
    Try,
    Var,
    Const,
    While,
    With,
    New,
    This,
    Super,
    Class,
    Extends,
    Export,
    Import,
    Null,
    True,
    False,
    In,
    InstanceOf,
    TypeOf,
    Void,
    Delete,
}

use Tt::*;

impl Tt {
    /// `type.keyword`: the keyword a keyword token type stands for.
    pub fn keyword(self) -> Option<&'static str> {
        Some(match self {
            Break => "break",
            Case => "case",
            Catch => "catch",
            Continue => "continue",
            Debugger => "debugger",
            Default => "default",
            Do => "do",
            Else => "else",
            Finally => "finally",
            For => "for",
            Function => "function",
            If => "if",
            Return => "return",
            Switch => "switch",
            Throw => "throw",
            Try => "try",
            Var => "var",
            Const => "const",
            While => "while",
            With => "with",
            New => "new",
            This => "this",
            Super => "super",
            Class => "class",
            Extends => "extends",
            Export => "export",
            Import => "import",
            Null => "null",
            True => "true",
            False => "false",
            In => "in",
            InstanceOf => "instanceof",
            TypeOf => "typeof",
            Void => "void",
            Delete => "delete",
            _ => return None,
        })
    }

    pub fn from_keyword(word: &str) -> Option<Tt> {
        Some(match word {
            "break" => Break,
            "case" => Case,
            "catch" => Catch,
            "continue" => Continue,
            "debugger" => Debugger,
            "default" => Default,
            "do" => Do,
            "else" => Else,
            "finally" => Finally,
            "for" => For,
            "function" => Function,
            "if" => If,
            "return" => Return,
            "switch" => Switch,
            "throw" => Throw,
            "try" => Try,
            "var" => Var,
            "const" => Const,
            "while" => While,
            "with" => With,
            "new" => New,
            "this" => This,
            "super" => Super,
            "class" => Class,
            "extends" => Extends,
            "export" => Export,
            "import" => Import,
            "null" => Null,
            "true" => True,
            "false" => False,
            "in" => In,
            "instanceof" => InstanceOf,
            "typeof" => TypeOf,
            "void" => Void,
            "delete" => Delete,
            _ => return None,
        })
    }

    pub fn is_keyword(self) -> bool {
        self.keyword().is_some()
    }

    pub fn before_expr(self) -> bool {
        matches!(
            self,
            BracketL
                | BraceL
                | ParenL
                | Comma
                | Semi
                | Colon
                | Question
                | Arrow
                | Ellipsis
                | DollarBraceL
                | Eq
                | Assign
                | Prefix
                | LogicalOR
                | LogicalAND
                | BitwiseOR
                | BitwiseXOR
                | BitwiseAND
                | Equality
                | Relational
                | BitShift
                | PlusMin
                | Modulo
                | Star
                | Slash
                | StarStar
                | Coalesce
                | Case
                | Default
                | Do
                | Else
                | Return
                | Throw
                | New
                | Extends
                | In
                | InstanceOf
                | TypeOf
                | Void
                | Delete
        )
    }

    pub fn starts_expr(self) -> bool {
        matches!(
            self,
            Num | Regexp
                | String
                | Name
                | PrivateId
                | BracketL
                | BraceL
                | ParenL
                | BackQuote
                | DollarBraceL
                | IncDec
                | Prefix
                | PlusMin
                | Function
                | New
                | This
                | Super
                | Class
                | Import
                | Null
                | True
                | False
                | TypeOf
                | Void
                | Delete
        )
    }

    pub fn is_loop(self) -> bool {
        matches!(self, Do | For | While)
    }

    pub fn is_assign(self) -> bool {
        matches!(self, Eq | Assign)
    }

    pub fn prefix(self) -> bool {
        matches!(self, IncDec | Prefix | PlusMin | TypeOf | Void | Delete)
    }

    pub fn postfix(self) -> bool {
        self == IncDec
    }

    pub fn binop(self) -> Option<u8> {
        Some(match self {
            LogicalOR | Coalesce => 1,
            LogicalAND => 2,
            BitwiseOR => 3,
            BitwiseXOR => 4,
            BitwiseAND => 5,
            Equality => 6,
            Relational | In | InstanceOf => 7,
            BitShift => 8,
            PlusMin => 9,
            Modulo | Star | Slash => 10,
            _ => return None,
        })
    }
}

/// A tokenizer context (`tokContexts`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ctx {
    BStat,
    BExpr,
    BTmpl,
    PStat,
    PExpr,
    QTmpl,
    FStat,
    FExpr,
    FExprGen,
    FGen,
}

impl Ctx {
    pub fn is_function(self) -> bool {
        matches!(self, Ctx::FStat | Ctx::FExpr | Ctx::FExprGen | Ctx::FGen)
    }
    pub fn is_expr(self) -> bool {
        matches!(
            self,
            Ctx::BExpr | Ctx::PExpr | Ctx::QTmpl | Ctx::FExpr | Ctx::FExprGen
        )
    }
    pub fn preserve_space(self) -> bool {
        self == Ctx::QTmpl
    }
    pub fn generator(self) -> bool {
        matches!(self, Ctx::FExprGen | Ctx::FGen)
    }
}

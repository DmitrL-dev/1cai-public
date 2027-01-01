//! Syntax shared by the restricted BSL reader and its evaluator.
//! The only production source is bundled with this crate at build time.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Fault {
    pub(super) code: &'static str,
    pub(super) line: usize,
}

pub(super) type Outcome<T> = Result<T, Fault>;

#[derive(Debug)]
pub(super) struct Function {
    pub(super) line: usize,
    pub(super) name: String,
    pub(super) params: Vec<String>,
    pub(super) body: Vec<Statement>,
}

#[derive(Debug)]
pub(super) struct Statement {
    pub(super) line: usize,
    pub(super) kind: Kind,
}

#[derive(Debug)]
pub(super) struct Branch {
    pub(super) line: usize,
    pub(super) condition: Expr,
    pub(super) body: Vec<Statement>,
}

#[derive(Debug)]
pub(super) enum Kind {
    Assign(String, Expr),
    SetField(String, String, Expr),
    Invoke(Expr),
    If(Vec<Branch>, Vec<Statement>),
    Each(String, Expr, Vec<Statement>),
    Return(Expr),
}

#[derive(Debug)]
pub(super) enum Expr {
    Undefined,
    Bool(bool),
    Number(i64),
    Text(String),
    Var(String),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    New(String, Vec<Expr>),
    Call(String, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<Expr>, Box<Expr>),
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Unary {
    Not,
    Neg,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Binary {
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Add,
    And,
}

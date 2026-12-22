use std::fmt;

use errors::SimpleSpan;
use ordered_float::OrderedFloat;
use symbols::interner::Symbol;

use crate::ty::{LiteralType, Type, TypeKind};
use crate::type_provider::TypeStorage;

/// A single physical source file. Imports are resolved before semantic analysis.
pub struct SourceUnit {
    pub imports: Vec<Import>,
    pub statements: Vec<Stmt>,
}

pub struct Import {
    pub names: Vec<Symbol>,
    pub path: Vec<Symbol>,
    pub span: SimpleSpan,
}

#[derive(Clone, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,
    Not,
    Pos,
}

#[derive(Clone, Debug)]
pub struct UnaryOpExpr {
    pub op: UnaryOp,
    pub rhs: Box<Expr>,
}

#[derive(Clone, Debug)]
pub struct BinOpExpr {
    pub lhs: Box<Expr>,
    pub op: BinOp,
    pub rhs: Box<Expr>,
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Gt => ">",
            BinOp::Lt => "<",
            BinOp::Ge => ">=",
            BinOp::Le => "<=",
            BinOp::And => "&&",
            BinOp::Or => "||",
            BinOp::Assign => "=",
            BinOp::AddAssign => "+=",
            BinOp::SubAssign => "-=",
            BinOp::MulAssign => "*=",
            BinOp::DivAssign => "/=",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Literal {
    Str(String),
    Int(i64),
    Float(OrderedFloat<f64>),
    Bool(bool),
    Nil,
}

impl fmt::Display for Literal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Literal::Str(i) => write!(f, "{i}"),
            Literal::Int(i) => write!(f, "{i}"),
            Literal::Float(i) => write!(f, "{i}"),
            Literal::Bool(i) => write!(f, "{i}"),
            Literal::Nil => f.write_str("Nil"),
        }
    }
}

impl Literal {
    pub fn literal_type(&self, span: SimpleSpan, type_store: &mut TypeStorage) -> Type {
        let kind = match self {
            Literal::Int(_) => TypeKind::UnresolvedLiteral(LiteralType::Int),
            Literal::Float(_) => TypeKind::UnresolvedLiteral(LiteralType::Float),
            Literal::Bool(_) => TypeKind::UnresolvedLiteral(LiteralType::Bool),
            Literal::Nil => TypeKind::Nil,
            Literal::Str(_) => unreachable!("string literals are resolved directly"),
        };
        Type::new(type_store.add(kind), span)
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// Ownership lowering only. Evaluate once and retain each inline buffer.
    Copy(Box<Expr>),
    /// Ownership lowering only. Execute drop-flag updates or cleanup, then
    /// evaluate and yield the value.
    Sequence(Vec<Expr>, Box<Expr>),
    /// A borrowed call argument. Bind the evaluated value until the call
    /// returns, then run its destructor expressions in order.
    Temporary(Box<Expr>, Symbol, Vec<Expr>),
    Literal(Literal),
    Variable(Symbol),
    FunctionValue(Symbol),
    Closure(Box<Function>),
    ClosureValue {
        function: Symbol,
        captures: Vec<Expr>,
        environment: Type,
        destructor: Symbol,
    },
    DropClosure(Box<Expr>),
    Array(Vec<Expr>),
    Tuple(Vec<Expr>),
    UnaryOp(UnaryOpExpr),
    BinOp(BinOpExpr),
    Call(CallExpr),
    Index(Box<Expr>, Box<Expr>),
    Access(Box<Expr>, Symbol),
    StructInstantiation(StructInstantiationExpr),
    Match(MatchExpr),
    /// Explicit Result propagation. Type checking resolves the enclosing
    /// return type; ownership lowering fills the failure-edge cleanup.
    Try {
        operand: Box<Expr>,
        return_ty: Option<Type>,
        cleanup: Vec<Stmt>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        r#else: Box<Expr>,
    },
    Record(Vec<(Symbol, Expr)>),
    Coercion {
        expr: Box<Expr>,
        ty: Type,
    },
}

#[derive(Clone, Debug)]
pub struct MatchExpr {
    pub subject: Box<Expr>,
    pub consuming: bool,
    pub arms: Vec<MatchArm>,
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub case: Symbol,
    pub binding: Option<Symbol>,
    pub value: Expr,
    pub cleanup: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct CallExpr {
    pub callee: Box<Expr>,
    pub generic_args: Option<Vec<Type>>,
    pub args: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct StructInstantiationExpr {
    pub name: Symbol,
    pub generic_args: Option<Vec<Type>>,
    pub fields: Vec<(Symbol, Expr)>,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
    pub span: SimpleSpan,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ParamMode {
    #[default]
    Borrow,
    Mutate,
    Consume,
}

impl ParamMode {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Borrow => "",
            Self::Mutate => "mut ",
            Self::Consume => "consuming ",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Param {
    pub name: Symbol,
    pub ty: Type,
    pub mode: ParamMode,
}

#[derive(Clone, Debug)]
pub struct Prototype {
    pub name: Symbol,
    pub generic_params: Option<Vec<GenericParameter>>,
    pub params: Vec<Param>,
    pub ty: Type,
    pub is_pub: bool,
    pub is_extern: bool,
    pub is_static: bool,
}

pub type TypedIdentifier = (Symbol, Type);
pub type GenericParameter = (Symbol, GenericBounds);

#[derive(Clone, Debug)]
pub struct GenericBounds {
    pub span: SimpleSpan,
    pub protocols: Vec<Type>,
    pub associated: Vec<GenericParameter>,
}

#[derive(Clone, Debug)]
pub struct ConditionalConformance {
    pub protocol: Symbol,
    pub parameter: Symbol,
    pub bounds: GenericBounds,
    pub methods: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub prototype: Prototype,
    pub body: Vec<Stmt>,
}

impl Stmt {
    /// Lower a for-in to ordinary calls and a scoped while. The compiler-only
    /// iterator binding cannot collide with a name written in source.
    pub fn for_in(
        binding: Symbol,
        source: Expr,
        body: Vec<Stmt>,
        span: SimpleSpan,
        types: &mut TypeStorage,
    ) -> Self {
        let state = Symbol::intern(&format!("$for_iter_{}", span.start));
        let source_span = source.span;
        let create = Self::iterator_call("Builtin_iteratorFor", source, types);
        let init = Self::inferred_binding(state, true, create, source_span, types);
        let state_expr = Expr::variable(state, source_span, types);
        let condition = Self::iterator_call("Builtin_iteratorHasNext", state_expr, types);
        let state_expr = Expr::variable(state, source_span, types);
        let next = Self::iterator_call("Builtin_iteratorNext", state_expr, types);
        let bind = Self::inferred_binding(binding, false, next, span, types);
        let mut loop_body = vec![bind];
        loop_body.extend(body);
        let loop_stmt = Self::new(StmtKind::While(condition, loop_body), span);
        Self::new(StmtKind::Block(vec![init, loop_stmt]), span)
    }

    fn iterator_call(name: &str, argument: Expr, types: &mut TypeStorage) -> Expr {
        let span = argument.span;
        let func = Expr::variable(Symbol::intern(name), span, types);
        Expr::call(func, None, vec![argument], span, types)
    }

    fn inferred_binding(
        name: Symbol,
        mutable: bool,
        value: Expr,
        span: SimpleSpan,
        types: &mut TypeStorage,
    ) -> Stmt {
        let ty = Type::new(types.add(TypeKind::Unknown), span);
        Self::new(StmtKind::VarDecl(name, mutable, ty, Some(value)), span)
    }
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Block(Vec<Stmt>),
    If {
        cond: Expr,
        body: Vec<Stmt>,
        r#else: Vec<Stmt>,
    },
    Return(Option<Expr>),
    While(Expr, Vec<Stmt>),
    For {
        init: Box<Stmt>,
        cond: Expr,
        inc: Expr,
        body: Vec<Stmt>,
    },
    Break,
    Continue,
    VarDecl(Symbol, bool, Type, Option<Expr>),
    Expr(Expr),
    Fn(Box<Function>),
    Prototype(Prototype),
    Struct(UncompiledCompositeType),
    Protocol(UncompiledProtocol),
    Type(bool, TypedIdentifier, Vec<Symbol>),
    GlobalDecl(GlobalDecl), // internal
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: SimpleSpan,
}

impl Stmt {
    pub fn new(kind: StmtKind, span: SimpleSpan) -> Self {
        Self { kind, span }
    }
}

pub type GlobalDecl = (Symbol, Type);

#[derive(Clone, Debug)]
pub struct UncompiledCompositeType {
    pub is_pub: bool,
    pub cases: Vec<Symbol>,
    pub name: Symbol,
    pub generic_params: Option<Vec<GenericParameter>>,
    pub body: Vec<Stmt>,
    pub conformances: Vec<Symbol>,
    pub conditional: Vec<ConditionalConformance>,
}

#[derive(Clone, Debug)]
pub struct UncompiledProtocol {
    pub is_pub: bool,
    pub associated_types: Vec<Symbol>,
    pub name: Symbol,
    pub methods: Vec<Prototype>,
}

fn fmt_joined<T>(
    f: &mut fmt::Formatter<'_>,
    items: &[T],
    mut each: impl FnMut(&mut fmt::Formatter<'_>, &T) -> fmt::Result,
) -> fmt::Result {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        each(f, item)?;
    }
    Ok(())
}

fn fmt_generic_args(f: &mut fmt::Formatter<'_>, args: Option<&[Type]>) -> fmt::Result {
    if let Some(args) = args {
        f.write_str("<")?;
        fmt_joined(f, args, |f, t| write!(f, "{t}"))?;
        f.write_str(">")?;
    }
    Ok(())
}

fn fmt_indented(f: &mut fmt::Formatter<'_>, stmts: &[Stmt], prefix: &str) -> fmt::Result {
    let cont = format!("\n{prefix}");
    for stmt in stmts {
        writeln!(f, "{prefix}{}", stmt.to_string().replace('\n', &cont))?;
    }
    Ok(())
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind)
    }
}

impl fmt::Display for ExprKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExprKind::Match(m) => {
                let mode = if m.consuming { "consuming " } else { "" };
                write!(f, "match {mode}{} {{ ", m.subject)?;
                for arm in &m.arms {
                    write!(f, "{}", arm.case)?;
                    if let Some(name) = arm.binding {
                        write!(f, "({name})")?;
                    }
                    write!(f, " => {}, ", arm.value)?;
                }
                f.write_str("}")
            }
            ExprKind::Try { operand, .. } => write!(f, "try {operand}"),
            ExprKind::Literal(literal) => write!(f, "{literal}"),
            ExprKind::Temporary(value, _, _) => write!(f, "temporary({value})"),
            ExprKind::Sequence(effects, value) => {
                f.write_str("sequence(")?;
                for effect in effects {
                    write!(f, "{effect}; ")?;
                }
                write!(f, "{value})")
            }
            ExprKind::Copy(value) => write!(f, "copy({value})"),
            ExprKind::FunctionValue(name) | ExprKind::Variable(name) => write!(f, "{name}"),
            ExprKind::Closure(..) => f.write_str("closure"),
            ExprKind::ClosureValue { function, .. } => write!(f, "{function} with captures"),
            ExprKind::DropClosure(value) => write!(f, "drop closure {value}"),
            ExprKind::Array(exprs) => {
                f.write_str("[")?;
                fmt_joined(f, exprs, |f, e| write!(f, "{e}"))?;
                f.write_str("]")
            }
            ExprKind::Tuple(exprs) => {
                f.write_str("(")?;
                fmt_joined(f, exprs, |f, e| write!(f, "{e}"))?;
                f.write_str(")")
            }
            ExprKind::UnaryOp(op) => write!(f, "{op}"),
            ExprKind::BinOp(op) => write!(f, "{op}"),
            ExprKind::Call(call) => write!(f, "{call}"),
            ExprKind::Index(lhs, idx) => write!(f, "{lhs}[{idx}]"),
            ExprKind::Access(obj, field) => write!(f, "{obj}.{field}"),
            ExprKind::StructInstantiation(inst) => write!(f, "{inst}"),
            ExprKind::Ternary { cond, then, r#else } => {
                write!(f, "{cond} ? {then} : {}", r#else)
            }
            ExprKind::Record(items) => {
                f.write_str("{ ")?;
                fmt_joined(f, items, |f, (k, v)| write!(f, "{k}: {v}"))?;
                f.write_str(" }")
            }
            ExprKind::Coercion { expr, ty } => write!(f, "({expr} as {ty})"),
        }
    }
}

impl fmt::Display for CallExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.callee)?;
        fmt_generic_args(f, self.generic_args.as_deref())?;
        f.write_str("(")?;
        fmt_joined(f, &self.args, |f, e| write!(f, "{e}"))?;
        f.write_str(")")
    }
}

impl fmt::Display for StructInstantiationExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "new {}", self.name)?;
        fmt_generic_args(f, self.generic_args.as_deref())?;
        f.write_str(" { ")?;
        fmt_joined(f, &self.fields, |f, (k, v)| write!(f, "{k}: {v}"))?;
        f.write_str(" }")
    }
}

impl fmt::Display for UnaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
            UnaryOp::Pos => "+",
        })
    }
}

impl fmt::Display for UnaryOpExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.op, self.rhs)
    }
}

impl fmt::Display for BinOpExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.lhs, self.op, self.rhs)
    }
}

impl fmt::Display for Stmt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind)
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} {{", self.prototype)?;
        fmt_indented(f, &self.body, "\t")?;
        f.write_str("}")
    }
}

impl fmt::Display for Prototype {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fn {} (", self.name)?;
        fmt_joined(f, &self.params, |f, p| {
            write!(f, "{}{}: {}", p.mode.prefix(), p.name, p.ty)
        })?;
        write!(f, ") -> {}", self.ty)
    }
}

impl fmt::Display for StmtKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StmtKind::Block(body) => {
                writeln!(f, "{{")?;
                fmt_indented(f, body, "\t")?;
                f.write_str("}")
            }
            StmtKind::If { cond, body, r#else } => {
                writeln!(f, "if {cond} {{")?;
                fmt_indented(f, body, "\t")?;
                f.write_str("}")?;
                if !r#else.is_empty() {
                    writeln!(f, " else {{")?;
                    fmt_indented(f, r#else, "\t")?;
                    f.write_str("}")?;
                }
                Ok(())
            }
            StmtKind::Return(expr) => match expr {
                Some(e) => write!(f, "ret {e}"),
                None => f.write_str("ret Nil"),
            },
            StmtKind::While(..) => f.write_str("While"),
            StmtKind::For { .. } => f.write_str("For"),
            StmtKind::Break => f.write_str("break"),
            StmtKind::Continue => f.write_str("continue"),
            StmtKind::VarDecl(name, _, ty, expr) => match expr {
                Some(e) => write!(f, "let {name}: {ty} = {e}"),
                None => write!(f, "let {name}: {ty} = Nil"),
            },
            StmtKind::Expr(expr) => write!(f, "({expr})"),
            StmtKind::Fn(func) => write!(f, "{func}"),
            StmtKind::Prototype(proto) => write!(f, "{proto}"),
            StmtKind::Struct(struct_ty) => {
                if !struct_ty.cases.is_empty() {
                    writeln!(f, "enum {} {{", struct_ty.name)?;
                    for case in &struct_ty.cases {
                        write!(f, "  case {case}")?;
                        for member in &struct_ty.body {
                            if let StmtKind::VarDecl(n, _, ty, _) = &member.kind
                                && n == case
                            {
                                write!(f, "({ty})")?;
                            }
                        }
                        writeln!(f, ";")?;
                    }
                    return f.write_str("}");
                }
                writeln!(f, "struct {} {{", struct_ty.name)?;
                fmt_indented(f, &struct_ty.body, "")?;
                f.write_str("}")
            }
            StmtKind::Type(..) => f.write_str("Type"),
            StmtKind::GlobalDecl((name, ty)) => write!(f, "let {name}: {ty}"),
            StmtKind::Protocol(..) => f.write_str("Protocol"),
        }
    }
}

impl Expr {
    pub fn new(kind: ExprKind, ty: Type, span: SimpleSpan) -> Self {
        Self { kind, ty, span }
    }

    pub fn take_kind(&mut self) -> ExprKind {
        std::mem::replace(&mut self.kind, ExprKind::Literal(Literal::Nil))
    }

    pub(crate) fn untyped(kind: ExprKind, span: SimpleSpan, store: &mut TypeStorage) -> Self {
        Self::new(kind, Type::new(store.add(TypeKind::Unknown), span), span)
    }

    pub(crate) fn variable(name: Symbol, span: SimpleSpan, store: &mut TypeStorage) -> Self {
        Self::untyped(ExprKind::Variable(name), span, store)
    }

    pub(crate) fn string(text: String, span: SimpleSpan, store: &mut TypeStorage) -> Self {
        Self::untyped(ExprKind::Literal(Literal::Str(text)), span, store)
    }

    pub(crate) fn binary(lhs: Self, op: BinOp, rhs: Self, store: &mut TypeStorage) -> Self {
        let span = SimpleSpan {
            end: rhs.span.end,
            ..lhs.span
        };
        Self::untyped(
            ExprKind::BinOp(BinOpExpr {
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            }),
            span,
            store,
        )
    }

    pub(crate) fn call(
        callee: Self,
        generic_args: Option<Vec<Type>>,
        args: Vec<Self>,
        span: SimpleSpan,
        store: &mut TypeStorage,
    ) -> Self {
        Self::untyped(
            ExprKind::Call(CallExpr {
                callee: Box::new(callee),
                generic_args,
                args,
            }),
            span,
            store,
        )
    }
}

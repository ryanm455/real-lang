use ordered_float::OrderedFloat;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use symbols::interner::Symbol;

use crate::ty::{StandardLibraryType, Type, TypeKind};
use crate::type_provider::TypeStorage;
use errors::{FileId, SimpleSpan};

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

#[derive(Clone, Debug)]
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
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            BinOp::Add => write!(f, "+"),
            BinOp::Sub => write!(f, "-"),
            BinOp::Mul => write!(f, "*"),
            BinOp::Div => write!(f, "/"),
            BinOp::Mod => write!(f, "%"),
            BinOp::Eq => write!(f, "=="),
            BinOp::Ne => write!(f, "!="),
            BinOp::Gt => write!(f, ">"),
            BinOp::Lt => write!(f, "<"),
            BinOp::Ge => write!(f, ">="),
            BinOp::Le => write!(f, "<="),
            BinOp::And => write!(f, "&&"),
            BinOp::Or => write!(f, "||"),
            BinOp::Assign => write!(f, "="),
            BinOp::AddAssign => write!(f, "+="),
            BinOp::SubAssign => write!(f, "-="),
            BinOp::MulAssign => write!(f, "*="),
            BinOp::DivAssign => write!(f, "/="),
        }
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
            Literal::Str(i) => write!(f, "{}", i),
            Literal::Int(i) => write!(f, "{}", i),
            Literal::Float(i) => write!(f, "{}", i),
            Literal::Bool(i) => write!(f, "{}", i),
            Literal::Nil => write!(f, "Nil"),
        }
    }
}

impl Literal {
    pub fn literal_type(&self, span: SimpleSpan, type_store: &mut TypeStorage) -> Type {
        let kind = match self {
            Literal::Nil => TypeKind::Nil,
            _ => TypeKind::UnresolvedLiteral(self.clone().into()),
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
    Closure(Rc<RefCell<Function>>),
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

impl MatchExpr {
    pub fn map_exprs<E>(
        mut self,
        mut transform: impl FnMut(Expr) -> Result<Expr, E>,
    ) -> Result<Self, E> {
        self.subject = Box::new(transform(*self.subject)?);
        self.arms = self
            .arms
            .into_iter()
            .map(|arm| {
                Ok(MatchArm {
                    value: transform(arm.value)?,
                    cleanup: arm
                        .cleanup
                        .into_iter()
                        .map(&mut transform)
                        .collect::<Result<_, _>>()?,
                    ..arm
                })
            })
            .collect::<Result<_, E>>()?;
        Ok(self)
    }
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

#[derive(Clone, Debug)]
pub struct Prototype {
    pub modes: Vec<ParamMode>,
    pub name: Symbol,
    pub generic_params: Option<Vec<GenericParameter>>,
    pub args: Vec<TypedIdentifier>,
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
        let cond = Expr::new(
            ExprKind::Literal(Literal::Bool(true)),
            Type::new(
                types.add(TypeKind::Builtin(crate::ty::BuiltinType::Bool)),
                span,
            ),
            span,
        );
        Self::new(
            StmtKind::If {
                cond,
                body: vec![init, loop_stmt],
                r#else: None,
            },
            span,
        )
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
    If {
        cond: Expr,
        body: Vec<Stmt>,
        r#else: Option<Box<Stmt>>,
    },
    Else(Vec<Stmt>),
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
    Fn(Rc<RefCell<Function>>),
    Prototype(Rc<RefCell<Prototype>>),
    Struct(UncompiledCompositeType),
    Protocol(UncompiledProtocol),
    Type(bool, TypedIdentifier, Vec<Symbol>),

    ExternBlock(Vec<Stmt>),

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

    pub fn new_dummy(kind: StmtKind, file_id: FileId) -> Self {
        Self {
            kind,
            span: SimpleSpan::dummy(file_id),
        }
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
    pub methods: Vec<Rc<RefCell<Prototype>>>,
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
                write!(f, "}}")
            }
            ExprKind::Literal(literal) => write!(f, "{}", literal),
            ExprKind::Temporary(value, _, _) => write!(f, "temporary({value})"),
            ExprKind::Sequence(effects, value) => {
                write!(f, "sequence(")?;
                for effect in effects {
                    write!(f, "{effect}; ")?;
                }
                write!(f, "{value})")
            }
            ExprKind::Copy(value) => write!(f, "copy({value})"),
            ExprKind::FunctionValue(name) => write!(f, "{name}"),
            ExprKind::Closure(..) => write!(f, "closure"),
            ExprKind::ClosureValue { function, .. } => write!(f, "{function} with captures"),
            ExprKind::DropClosure(value) => write!(f, "drop closure {value}"),
            ExprKind::Variable(symbol) => write!(f, "{}", symbol),
            ExprKind::Array(exprs) => write!(
                f,
                "[{}]",
                exprs
                    .iter()
                    .map(|e| format!("{}", e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::Tuple(exprs) => write!(
                f,
                "({})",
                exprs
                    .iter()
                    .map(|e| format!("{}", e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::UnaryOp(unary_op_expr) => write!(f, "{}", unary_op_expr),
            ExprKind::BinOp(bin_op_expr) => write!(f, "{}", bin_op_expr),
            ExprKind::Call(call_expr) => write!(f, "{}", call_expr),
            ExprKind::Index(expr, expr1) => write!(f, "{}[{}]", expr, expr1),
            ExprKind::Access(expr, symbol) => write!(f, "{}.{}", expr, symbol),
            ExprKind::StructInstantiation(inst_expr) => write!(f, "{}", inst_expr),
            ExprKind::Ternary { cond, then, r#else } => {
                write!(f, "{} ? {} : {}", cond, then, r#else)
            }
            ExprKind::Record(items) => write!(
                f,
                "{{ {} }}",
                items
                    .iter()
                    .map(|e| format!("{}: {}", e.0, e.1))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ExprKind::Coercion { expr, ty } => write!(f, "({} as {})", expr, ty),
        }
    }
}

impl fmt::Display for CallExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let generic_args = self
            .generic_args
            .as_ref()
            .map(|g| {
                format!(
                    "<{}>",
                    g.iter()
                        .map(|t| format!("{}", t))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
            .unwrap_or_default();
        let args = self
            .args
            .iter()
            .map(|e| format!("{}", e))
            .collect::<Vec<_>>()
            .join(", ");
        write!(f, "{}{}({})", self.callee, generic_args, args)
    }
}

impl fmt::Display for StructInstantiationExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let generic_args = self
            .generic_args
            .as_ref()
            .map(|g| {
                format!(
                    "<{}>",
                    g.iter()
                        .map(|t| format!("{}", t))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
            .unwrap_or_default();
        let fields = self
            .fields
            .iter()
            .map(|e| format!("{}: {}", e.0, e.1))
            .collect::<Vec<_>>()
            .join(", ");
        write!(f, "new {}{} {{ {} }}", self.name, generic_args, fields)
    }
}

impl fmt::Display for UnaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnaryOp::Neg => write!(f, "-"),
            UnaryOp::Not => write!(f, "!"),
            UnaryOp::Pos => write!(f, "+"),
        }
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
        for stmt in &self.body {
            writeln!(
                f,
                "\t{}",
                format!("{}", stmt)
                    .split("\n")
                    .collect::<Vec<_>>()
                    .join("\n\t")
            )?;
        }
        write!(f, "}}")
    }
}

impl fmt::Display for Prototype {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let args = self
            .args
            .iter()
            .zip(&self.modes)
            .map(|(a, mode)| {
                let prefix = match mode {
                    ParamMode::Borrow => "",
                    ParamMode::Mutate => "mut ",
                    ParamMode::Consume => "consuming ",
                };
                format!("{prefix}{}: {}", a.0, a.1)
            })
            .collect::<Vec<_>>()
            .join(", ");
        write!(f, "fn {} ({}) -> {}", self.name, args, self.ty)
    }
}

impl fmt::Display for StmtKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StmtKind::If { cond, body, r#else } => {
                writeln!(f, "if {} {{", cond)?;
                for stmt in body {
                    writeln!(
                        f,
                        "\t{}",
                        format!("{}", stmt)
                            .split("\n")
                            .collect::<Vec<_>>()
                            .join("\n\t")
                    )?;
                }

                write!(
                    f,
                    "}}{}",
                    r#else
                        .as_ref()
                        .map(|s| format!(" {}", s))
                        .unwrap_or("".to_string())
                )
            }
            StmtKind::Else(..) => write!(f, "Else"),
            StmtKind::Return(expr) => write!(
                f,
                "ret {}",
                expr.as_ref()
                    .map(|f| format!("{}", f))
                    .unwrap_or("Nil".to_string())
            ),
            StmtKind::While(..) => write!(f, "While"),
            StmtKind::For { .. } => write!(f, "For"),
            StmtKind::Break => write!(f, "break"),
            StmtKind::Continue => write!(f, "continue"),
            StmtKind::VarDecl(name, _, ty, expr) => write!(
                f,
                "let {}: {} = {}",
                name,
                ty,
                expr.as_ref()
                    .map(|f| format!("{}", f))
                    .unwrap_or("Nil".to_string())
            ),
            StmtKind::Expr(expr) => write!(f, "({})", expr),
            StmtKind::Fn(func) => write!(f, "{}", func.borrow()),
            StmtKind::Prototype(proto) => write!(f, "{}", proto.borrow()),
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
                    return write!(f, "}}");
                }
                writeln!(f, "struct {} {{", struct_ty.name)?;
                for stmt in struct_ty.body.iter() {
                    writeln!(
                        f,
                        "{}",
                        format!("{}", stmt)
                            .split("\n")
                            .collect::<Vec<_>>()
                            .join("\n\t")
                    )?;
                }
                write!(f, "\n}}")
            }
            StmtKind::Type(..) => write!(f, "Type"),
            StmtKind::ExternBlock(..) => write!(f, "Extern Block"),
            StmtKind::GlobalDecl((name, ty)) => write!(f, "let {}: {}", name, ty),
            StmtKind::Protocol(..) => write!(f, "Protocol"),
        }
    }
}

impl Expr {
    pub fn new(kind: ExprKind, ty: Type, span: SimpleSpan) -> Self {
        Self { kind, ty, span }
    }

    fn untyped(kind: ExprKind, span: SimpleSpan, store: &mut TypeStorage) -> Self {
        Self::new(kind, Type::new(store.add(TypeKind::Unknown), span), span)
    }

    pub(crate) fn variable(name: Symbol, span: SimpleSpan, store: &mut TypeStorage) -> Self {
        Self::untyped(ExprKind::Variable(name), span, store)
    }

    pub(crate) fn string(text: String, span: SimpleSpan, store: &mut TypeStorage) -> Self {
        let ty = store.add(TypeKind::StandardLibrary(StandardLibraryType::String));
        Self::new(
            ExprKind::Literal(Literal::Str(text)),
            Type::new(ty, span),
            span,
        )
    }

    pub(crate) fn binary(lhs: Self, op: BinOp, rhs: Self, store: &mut TypeStorage) -> Self {
        let span = SimpleSpan {
            end: rhs.span.end,
            ..lhs.span
        };
        let binary = BinOpExpr {
            lhs: Box::new(lhs),
            op,
            rhs: Box::new(rhs),
        };
        Self::untyped(ExprKind::BinOp(binary), span, store)
    }

    pub(crate) fn call(
        callee: Self,
        generic_args: Option<Vec<Type>>,
        args: Vec<Self>,
        span: SimpleSpan,
        store: &mut TypeStorage,
    ) -> Self {
        let call = CallExpr {
            callee: Box::new(callee),
            generic_args,
            args,
        };
        Self::untyped(ExprKind::Call(call), span, store)
    }

    pub fn new_dummy(kind: ExprKind, ty: Type, file_id: FileId) -> Self {
        Self {
            kind,
            ty,
            span: SimpleSpan::dummy(file_id),
        }
    }
}

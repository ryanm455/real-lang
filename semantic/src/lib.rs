use errors::{Diagnostic, FileId, SimpleSpan};
use symbols::interner::Symbol;
use syntax::{
    ast::{CallExpr, Expr, ExprKind, Stmt},
    ty::{Type, TypeKind},
    type_provider::TypeStorage,
};

pub mod analyzer;
pub mod desugar;
pub mod hoisting_main;
pub mod lambda_lift;
mod ownership;

pub use analyzer::Analyzer;

pub(crate) fn invalid(span: SimpleSpan, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(span, format!("Invalid operation: {}", message.into()))
}

pub(crate) fn mangle_method(owner: Symbol, method: impl std::fmt::Display) -> Symbol {
    Symbol::intern(&format!("{owner}_{method}"))
}

/// Synthesize a direct call to a 1-argument lowered method (`{Struct}_{method}`)
/// such as `_init` or `_drop`.
pub(crate) fn call_unary_method(
    store: &mut TypeStorage,
    target: Type,
    arg: Expr,
    method: &str,
    result_ty: Option<Type>,
    missing: impl FnOnce(Symbol, SimpleSpan) -> Diagnostic,
) -> Result<Expr, Diagnostic> {
    let span = arg.span;
    let Some(id) = target.get_kind(store).composite() else {
        return Err(invalid(span, "Invalid method target"));
    };
    let def = store.composite(id);
    let name = mangle_method(def.name, method);
    let func = def
        .method(Symbol::intern(method))
        .filter(|f| f.params.len() == 1)
        .cloned()
        .ok_or_else(|| missing(def.name, span))?;
    let ty = result_ty.unwrap_or(func.return_type);
    let callee_ty = Type::new(store.add(TypeKind::Function(func)), span);
    Ok(Expr::new(
        ExprKind::Call(CallExpr {
            callee: Box::new(Expr::new(ExprKind::Variable(name), callee_ty, span)),
            args: vec![arg],
            generic_args: None,
        }),
        ty,
        span,
    ))
}

/// Check frontend semantics, including ownership, without emitting or dumping code.
pub fn check_frontend(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
) -> Result<TypeStorage, Vec<Diagnostic>> {
    let mut type_store = analyzer::analysis(ast, file_id, type_store)?;
    desugar::desugar(ast, &mut type_store).map_err(|e| vec![e])?;
    ownership::lower(ast, &mut type_store).map_err(|e| vec![e])?;
    Ok(type_store)
}

pub fn semantic_processing(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
    analyze_only: bool,
) -> Result<TypeStorage, Vec<Diagnostic>> {
    let mut type_store = check_frontend(ast, file_id, type_store)?;

    if analyze_only {
        for stmt in ast {
            println!("{stmt}");
        }
        return Ok(type_store);
    }

    hoisting_main::hoist_main(ast, file_id, &mut type_store).map_err(|e| vec![e])?;
    lambda_lift::lambda_lift(ast, file_id, &mut type_store).map_err(|e| vec![e])?;
    Ok(type_store)
}

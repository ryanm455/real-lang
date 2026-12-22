use errors::{FileId, Located, SemanticError, SimpleSpan};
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

pub(crate) fn invalid(span: SimpleSpan, message: impl Into<String>) -> Located<SemanticError> {
    Located::new(
        SemanticError::InvalidOperation {
            message: message.into(),
        },
        span,
    )
}

/// Synthesize a direct call to a 1-argument lowered method (`{Struct}_{method}`)
/// such as `_init` or `_drop`.
pub(crate) fn call_unary_method(
    store: &mut TypeStorage,
    target: Type,
    arg: Expr,
    method: &str,
    result_ty: Option<Type>,
    missing: impl FnOnce(Symbol, SimpleSpan) -> Located<SemanticError>,
) -> Result<Expr, Located<SemanticError>> {
    let span = arg.span;
    let Some(def) = target.get_kind(store).composite().cloned() else {
        return Err(invalid(span, "Invalid method target"));
    };
    let def = def.borrow();
    let name = Symbol::intern(&format!("{}_{method}", def.name));
    let func = def
        .methods
        .iter()
        .find(|(n, f)| n.as_str() == method && f.params.len() == 1)
        .map(|(_, f)| f.clone())
        .ok_or_else(|| missing(def.name, span))?;
    drop(def);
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

pub fn semantic_processing(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
    analyze_only: bool,
) -> Result<TypeStorage, Vec<Located<SemanticError>>> {
    let type_store = analyzer::analysis(ast, file_id, type_store)?;
    let mut type_store = desugar::desugar(ast, file_id, type_store).map_err(|e| vec![e])?;
    ownership::lower(ast, &mut type_store).map_err(|e| vec![e])?;

    if analyze_only {
        for stmt in ast {
            println!("{stmt}");
        }
        return Ok(type_store);
    }

    let mut type_store =
        hoisting_main::hoist_main(ast, file_id, type_store).map_err(|e| vec![e])?;
    lambda_lift::lambda_lift(ast, file_id, &mut type_store).map_err(|e| vec![e])?;
    Ok(type_store)
}

//! Experimental lowering for inspecting typed programs. The native backend
//! consumes the typed AST directly, independently of this module.
use errors::{FileId, IRError, Located};
use syntax::{ast::Stmt, type_provider::TypeStorage};

pub mod ir;

mod builder;
mod func_transform;
mod global_builder;
mod transform;

pub use global_builder::GlobalBuilder;

pub fn compile_ir(
    ast: &[Stmt],
    file_id: FileId,
    type_store: &TypeStorage,
) -> Result<GlobalBuilder<ir::Ir>, Located<IRError>> {
    transform::transform(ast, file_id, type_store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use syntax::ast::StmtKind;

    #[test]
    fn inspection_preserves_the_input_and_shared_bodies() {
        let (ast, store) =
            syntax::parse("test.rl", "fn sample() { ret; }", TypeStorage::new()).unwrap();
        let output = compile_ir(&ast, FileId::new("test.rl"), &store).unwrap();
        assert!(output.to_string().contains("sample"));
        let StmtKind::Fn(f) = &ast[0].kind else {
            panic!()
        };
        assert_eq!(f.borrow().body.len(), 1);
    }
}

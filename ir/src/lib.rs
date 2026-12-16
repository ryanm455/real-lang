use errors::{FileId, IRError, Located, SimpleSpan};
use syntax::{ast::Stmt, type_provider::TypeStorage};

pub mod ir;

mod builder;
mod func_transform;
mod global_builder;
mod transform;

pub fn compile_ir(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    type_store: TypeStorage,
) -> Result<Vec<ir::Ir>, Vec<Located<IRError>>> {
    let global_builder = transform::transform(ast, file_id, type_store).map_err(|e| vec![e])?;

    println!("export:\n{}", global_builder);

    Ok(vec![])
}

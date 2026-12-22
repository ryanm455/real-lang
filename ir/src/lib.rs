//! Mid-end typed CFG IR, verifier, lowering, and optimization pipeline.
pub mod lower;
pub mod mir;
pub mod verify;

use errors::{Diagnostic, FileId};
use syntax::{ast::Stmt, type_provider::TypeStorage};

pub use lower::{is_builtin_name, lower_program};
pub use mir::*;
pub use verify::{verify_function, verify_program};

/// Lower post-`lambda_lift` AST to verified MIR.
pub fn build(ast: Vec<Stmt>, file_id: FileId, store: TypeStorage) -> Result<Program, Diagnostic> {
    let program = lower_program(ast, file_id, store)?;
    verify_program(&program)?;
    Ok(program)
}

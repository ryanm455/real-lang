use cranelift::prelude::*;
use cranelift_codegen::ir::GlobalValue;
use cranelift_module::DataId;
use cranelift_module::FuncId;
use cranelift_module::Module;
use cranelift_object::ObjectModule;
use errors::{CodegenError, FileId, Located, SimpleSpan};
use std::collections::HashMap;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ty;

pub mod compiler;
mod func_translator;

type ValueEnv = SymbolTable<Variable>;
type FuncEnv = HashMap<Symbol, FuncId>;
type GlobalEnv = HashMap<Symbol, GlobalValue>;
type GlobalVars = HashMap<Symbol, DataId>;

fn translate_ty(
    ty: &ty::Type,
    _module: &ObjectModule,
    file_id: FileId,
) -> Result<Option<types::Type>, Located<CodegenError>> {
    match ty {
        // ty::TypeKind::RawInt => Ok(Some(types::I64)),
        // ty::TypeKind::RawFloat => Ok(Some(types::F64)),
        // ty::TypeKind::RawChar => Ok(Some(types::I8)),
        // ty::TypeKind::RawBool => Ok(Some(types::I8)),
        // ty::TypeKind::Nil => Ok(None),
        // ty::TypeKind::Invalid | ty::TypeKind::Unknown => Err(CompileError::SemanticProcessingFailure(
        //     "Invalid or Unknown types can't exist after sematic analysis".to_owned(),
        // )),
        i => {
            return Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: format!("Unsupported type: {}", i),
                },
                SimpleSpan::new(0, 0, file_id),
            ))
        }
    }
}

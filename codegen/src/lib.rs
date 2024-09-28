use cranelift::prelude::*;
use cranelift_codegen::ir::GlobalValue;
use cranelift_module::DataId;
use cranelift_module::FuncId;
use cranelift_module::Module;
use cranelift_object::ObjectModule;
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

fn translate_ty(ty: &ty::Type, module: &ObjectModule) -> Result<Option<types::Type>, CompileError> {
    match ty {
        ty::Type::Int => Ok(Some(types::I64)),
        ty::Type::Float => Ok(Some(types::F64)),
        ty::Type::Char => Ok(Some(types::I8)),
        ty::Type::Bool => Ok(Some(types::I8)),
        ty::Type::Nil => Ok(None),
        ty::Type::Invalid | ty::Type::Unknown => Err(CompileError::SemanticProcessingFailure(
            "Invalid or Unknown types can't exist after sematic analysis".to_owned(),
        )),
        _ => Ok(Some(module.target_config().pointer_type())),
    }
}

#[derive(Debug)]
pub enum CompileError {
    UndefinedVariable(String),
    UndefinedBlock(String),
    UndefinedFunction(String),
    UnsupportedOperation,
    EmissionError(cranelift_object::object::write::Error),
    FunctionCompilationError(String),
    SemanticProcessingFailure(String),
}

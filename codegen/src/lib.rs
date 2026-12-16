use cranelift::prelude::*;
use cranelift_codegen::ir::GlobalValue;
use cranelift_module::DataId;
use cranelift_module::FuncId;
use errors::{CodegenError, Located};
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

use syntax::type_provider::TypeStorage;
use ty::{BuiltinType, TypeKind};

fn translate_ty(
    ty: &ty::Type,
    store: &TypeStorage,
) -> Result<Option<types::Type>, Located<CodegenError>> {
    // Single-field records use their field's representation, including at call boundaries.
    let mut current = *ty;
    let mut seen = std::collections::HashSet::new();
    while seen.insert(current.get_id()) {
        match current.get_kind(store) {
            TypeKind::Nil | TypeKind::Builtin(BuiltinType::Void) => return Ok(None),
            TypeKind::Builtin(BuiltinType::Int(64)) => return Ok(Some(types::I64)),
            TypeKind::Builtin(BuiltinType::Float(64)) => return Ok(Some(types::F64)),
            TypeKind::Builtin(BuiltinType::Bool) => return Ok(Some(types::I8)),
            TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => {
                let def = def.borrow();
                if let [(_, field_ty, _)] = def.fields.as_slice() {
                    current = *field_ty;
                    continue;
                }
                break;
            }
            _ => break,
        }
    }
    Err(Located::new(
        CodegenError::UnsupportedOperation {
            message: format!("Unsupported type: {}", ty.get_kind(store)),
        },
        ty.span,
    ))
}

fn value_type(ty: &ty::Type, store: &TypeStorage) -> Result<types::Type, Located<CodegenError>> {
    translate_ty(ty, store)?.ok_or_else(|| {
        Located::new(
            CodegenError::UnsupportedOperation {
                message: "Nil has no value representation".into(),
            },
            ty.span,
        )
    })
}

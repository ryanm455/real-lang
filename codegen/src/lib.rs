use cranelift::prelude::*;
use cranelift_module::{DataId, FuncId};
use errors::{Diagnostic, SimpleSpan};
use std::collections::HashMap;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ty;

pub mod compiler;
mod ffi;
mod func_translator;

type ValueEnv = SymbolTable<Variable>;
#[derive(Default)]
struct FuncEnv {
    ids: HashMap<Symbol, FuncId>,
    foreign: HashMap<Symbol, ffi::ForeignAbi>,
}
type GlobalVars = HashMap<Symbol, DataId>;

use syntax::type_provider::TypeStorage;
use ty::{BuiltinType, TypeKind};

mod layout;
use layout::{Layout, Layouts};

pub(crate) fn unsupported(span: SimpleSpan, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(span, format!("Unsupported operation: {}", message.into()))
}

pub(crate) fn module_error(
    span: SimpleSpan,
) -> impl FnOnce(cranelift_module::ModuleError) -> Diagnostic {
    move |error| unsupported(span, error.to_string())
}

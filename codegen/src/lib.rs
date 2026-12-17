use cranelift::prelude::*;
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
type GlobalVars = HashMap<Symbol, DataId>;

use syntax::type_provider::TypeStorage;
use ty::{BuiltinType, TypeKind};

mod layout;
use layout::{Layout, Layouts};

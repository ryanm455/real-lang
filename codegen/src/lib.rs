use cranelift::prelude::*;
use cranelift_module::{DataId, FuncId};
use errors::{Diagnostic, SimpleSpan};
use std::collections::HashMap;
use symbols::interner::Symbol;
use syntax::ty;

pub mod compiler;
mod ffi;
mod func_translator;

/// Register-chunk descriptor for a small internal aggregate passed/returned in registers.
#[derive(Clone, Debug)]
pub(crate) struct SmallAggregate {
    pub(crate) chunks: Vec<(i32, Type)>,
}

/// Calling convention overrides for non-extern, non-address-taken internal functions.
#[derive(Clone, Debug, Default)]
pub(crate) struct InternalAbi {
    /// Register chunks when returning a small aggregate in registers (instead of `return_slot`).
    pub(crate) result: Option<SmallAggregate>,
    /// Per-parameter register aggregate chunks (for non-`Mutate` small aggregates).
    pub(crate) params: Vec<Option<SmallAggregate>>,
    /// Indices of scalar `ParamMode::Mutate` parameters passed by value and returned in extra registers.
    pub(crate) scalar_mut_params: Vec<(usize, Type)>,
}

impl InternalAbi {
    pub(crate) fn is_scalar_mut(&self, index: usize) -> bool {
        self.scalar_mut_params.iter().any(|&(i, _)| i == index)
    }
}

#[derive(Default)]
struct FuncEnv {
    ids: HashMap<Symbol, FuncId>,
    foreign: HashMap<Symbol, ffi::ForeignAbi>,
    internal: HashMap<Symbol, InternalAbi>,
}
type GlobalVars = HashMap<Symbol, DataId>;

use syntax::type_provider::TypeStorage;
use ty::{BuiltinType, TypeKind};

mod layout;
use layout::{Layout, Layouts};

pub(crate) fn small_aggregate_chunks(layout: &Layout) -> Option<SmallAggregate> {
    if !layout.indirect() {
        return None;
    }
    let chunks = match (layout.size, layout.align) {
        (1, _) => vec![(0, types::I8)],
        (2, a) if a >= 2 => vec![(0, types::I16)],
        (4, a) if a >= 4 => vec![(0, types::I32)],
        (8, a) if a >= 8 => vec![(0, types::I64)],
        (16, a) if a >= 8 => vec![(0, types::I64), (8, types::I64)],
        _ => return None,
    };
    Some(SmallAggregate { chunks })
}

pub(crate) fn unsupported(span: SimpleSpan, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(span, format!("Unsupported operation: {}", message.into()))
}

pub(crate) fn module_error(
    span: SimpleSpan,
) -> impl FnOnce(cranelift_module::ModuleError) -> Diagnostic {
    move |error| unsupported(span, error.to_string())
}

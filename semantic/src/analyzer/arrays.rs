use super::*;
use syntax::ast::{Param, ParamMode};
use syntax::ty::BufferOp;

impl Analyzer {
    pub(super) fn array_literal(
        &mut self,
        items: &mut [Expr],
        expected: Type,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<Type, Diagnostic> {
        let mut visited = false;
        let element = if let TypeKind::Composite(cid) = expected.get_kind(&self.type_store)
            && let Some(element) = self
                .type_store
                .array_element(self.type_store.composite(*cid).name)
        {
            element
        } else {
            let Some(first) = items.first_mut() else {
                return Err(Diagnostic::error(
                    span,
                    "Cannot infer type for empty array element",
                ));
            };
            self.analyze_defaulted(first, resolving);
            visited = true;
            first.ty
        };
        for (index, item) in items.iter_mut().enumerate() {
            if index != 0 || !visited {
                self.check_expected(item, element, resolving);
            } else {
                self.coerce_expr_error(item, &element);
            }
        }
        self.instantiate_struct(Symbol::intern("Array"), &[element], span)
    }

    // Memory operations are available only inside the bundled library. The
    // type argument survives lowering so the backend uses the native stride.
    pub(super) fn buffer_call(
        &mut self,
        call: &mut CallExpr,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Option<Result<Type, Diagnostic>> {
        let ExprKind::Access(base, op) = &call.callee.kind else {
            return None;
        };
        if !matches!(base.kind, ExprKind::Variable(n) if n.as_str() == "Builtin") {
            return None;
        }
        let name = op.as_str();
        let op = match name {
            "allocate" => BufferOp::Allocate,
            "copy" => BufferOp::Copy,
            "moveWithin" => BufferOp::MoveWithin,
            "checkRange" => BufferOp::CheckRange,
            "take" => BufferOp::Take,
            "load" | "duplicate" | "destroy" => BufferOp::Load,
            "retain" => BufferOp::Retain,
            "release" => BufferOp::Release,
            "isUnique" => BufferOp::IsUnique,
            "store" | "initialize" => BufferOp::Store,
            "free" => BufferOp::Free,
            "sizeOf" => BufferOp::SizeOf,
            "needsDrop" => BufferOp::NeedsDrop,
            _ => return None,
        };
        let invalid = |msg: &str| Some(Err(crate::invalid(span, msg)));
        if !self.type_store.is_stdlib_file(span.file_id) {
            return invalid("Buffer operations are private to the standard library");
        }
        let Some([element]) = call.generic_args.as_deref() else {
            return invalid("Expected one element type");
        };
        self.resolve_type(element, None, resolving);
        let value = *element;
        let ptr = Type::new(
            self.type_store
                .add(TypeKind::Builtin(BuiltinType::RawPointer)),
            span,
        );
        let int = self.lookup_type(&Symbol::intern("Int"))?;
        let nil = self.type_store.nil(span);
        let bool_ty = self.lookup_type(&Symbol::intern("Bool"))?;
        let (params, result) = match op {
            BufferOp::Allocate => (vec![int], ptr),
            BufferOp::Copy => (vec![ptr, int, ptr, int, int], nil),
            BufferOp::MoveWithin => (vec![ptr, int, int, int, int], nil),
            BufferOp::CheckRange => (vec![int, int, int], nil),
            BufferOp::Store => (vec![ptr, int, int, value], nil),
            BufferOp::Load | BufferOp::Take => (vec![ptr, int, int], value),
            BufferOp::Free | BufferOp::Retain => (vec![ptr], nil),
            BufferOp::Release | BufferOp::IsUnique => (vec![ptr], bool_ty),
            BufferOp::NeedsDrop => (vec![], bool_ty),
            BufferOp::SizeOf => (vec![], int),
        };
        if params.len() != call.args.len() {
            return invalid("Invalid buffer operation arity");
        }
        for (arg, target) in call.args.iter_mut().zip(&params) {
            self.check_expected(arg, *target, resolving);
        }
        let symbol = Symbol::intern(&format!("@{name}"));
        let signature = FunctionType {
            // A detached outer buffer needs its own reference to each shared
            // element. Reuse the same implicit clone as a user subscript.
            borrows_result: name == "duplicate" && self.type_store.is_copyable(*element),
            buffer_op: Some((op, *element)),
            name: symbol,
            params: params
                .into_iter()
                .enumerate()
                .map(|(i, ty)| Param {
                    name: symbol,
                    ty,
                    mode: if name == "initialize" && i == 3 {
                        ParamMode::Consume
                    } else {
                        ParamMode::Borrow
                    },
                })
                .collect(),
            return_type: result,
            is_static: true,
            is_pub: false,
            parent: None,
        };
        call.callee.ty = Type::new(
            self.type_store.add(TypeKind::Function(Rc::new(signature))),
            span,
        );
        call.generic_args = None;
        call.callee.kind = ExprKind::Variable(symbol);
        Some(Ok(result))
    }
}

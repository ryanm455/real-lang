use super::*;
use syntax::ty::BufferOp;

impl Analyzer {
    pub(super) fn array_literal(
        &mut self,
        items: &mut [Expr],
        expected: Type,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Result<Type, Located<SemanticError>> {
        let mut visited = false;
        let element = if let TypeKind::CompositeInstance(def) = expected.get_kind(&self.type_store)
            && let Some(element) = self.type_store.array_element(def.borrow().name)
        {
            element
        } else {
            let Some(first) = items.first_mut() else {
                return Err(Located::new(
                    SemanticError::CannotInferType {
                        name: "empty array element".into(),
                    },
                    span,
                ));
            };
            self.analyze_expr(first, resolving);
            self.default_unresolved_in_expr(first);
            visited = true;
            self.argument_type(first.ty)
        };
        let target = self.convert_definition_to_instance(&element);
        for (index, item) in items.iter_mut().enumerate() {
            if index != 0 || !visited {
                self.analyze_expected(item, target, resolving);
            }
            self.coerce_expr_error(item, &target);
        }
        let def = self.instantiate_struct(Symbol::intern("Array"), &[element], span)?;
        Ok(self.convert_definition_to_instance(&def))
    }

    // Memory operations are available only inside the bundled library. The
    // type argument survives lowering so the backend uses the native stride.
    pub(super) fn buffer_call(
        &mut self,
        call: &mut CallExpr,
        span: SimpleSpan,
        resolving: &mut HashSet<Symbol>,
    ) -> Option<Result<Type, Located<SemanticError>>> {
        let ExprKind::Access(base, op) = &call.callee.kind else {
            return None;
        };
        if !matches!(base.kind, ExprKind::Variable(n) if n.as_str()=="Builtin") {
            return None;
        }
        let name = op.as_str();
        let op = match name {
            "allocate" => BufferOp::Allocate,
            "copy" => BufferOp::Copy,
            "moveWithin" => BufferOp::MoveWithin,
            "checkRange" => BufferOp::CheckRange,
            "take" => BufferOp::Take,
            "load" | "duplicate" => BufferOp::Load,
            "retain" => BufferOp::Retain,
            "release" => BufferOp::Release,
            "isUnique" => BufferOp::IsUnique,
            "store" | "initialize" => BufferOp::Store,
            "free" => BufferOp::Free,
            "destroy" => BufferOp::Destroy,
            "sizeOf" => BufferOp::SizeOf,
            "needsDrop" => BufferOp::NeedsDrop,
            _ => return None,
        };
        let invalid = |msg: &str| {
            Some(Err(Located::new(
                SemanticError::InvalidOperation {
                    message: msg.into(),
                },
                span,
            )))
        };
        if span.file_id == self.file_id {
            return invalid("Buffer operations are private to the standard library");
        }
        let Some([element]) = call.generic_args.as_deref() else {
            return invalid("Expected one element type");
        };
        self.resolve_type(element, &None, resolving);
        let value = self.convert_definition_to_instance(element);
        let ptr = Type::new(
            self.type_store
                .add(TypeKind::Builtin(BuiltinType::RawPointer)),
            span,
        );
        let int = *self.symbol_table.lookup(&Symbol::intern("Int"))?;
        let int = self.convert_definition_to_instance(&int);
        let nil = Type::new(self.type_store.add(TypeKind::Nil), span);
        let (params, result) = match op {
            BufferOp::Allocate => (vec![int], ptr),
            BufferOp::Copy => (vec![ptr, ptr, int], nil),
            BufferOp::MoveWithin => (vec![ptr, int, int, int, int], nil),
            BufferOp::CheckRange => (vec![int, int, int], nil),
            BufferOp::Store => (vec![ptr, int, int, value], nil),
            BufferOp::Load | BufferOp::Take | BufferOp::Destroy => (vec![ptr, int, int], value),
            BufferOp::Free | BufferOp::Retain => (vec![ptr], nil),
            BufferOp::Release | BufferOp::IsUnique => {
                let flag = *self.symbol_table.lookup(&Symbol::intern("Bool"))?;
                (vec![ptr], self.convert_definition_to_instance(&flag))
            }
            BufferOp::NeedsDrop => {
                let flag = *self.symbol_table.lookup(&Symbol::intern("Bool"))?;
                (vec![], self.convert_definition_to_instance(&flag))
            }
            BufferOp::SizeOf => (vec![], int),
        };
        if params.len() != call.args.len() {
            return invalid("Invalid buffer operation arity");
        }
        for (arg, target) in call.args.iter_mut().zip(&params) {
            self.analyze_expected(arg, *target, resolving);
            self.coerce_expr_error(arg, target);
        }
        let symbol = Symbol::intern(&format!("@{name}"));
        let signature = FunctionType {
            modes: {
                let mut modes = vec![syntax::ast::ParamMode::Borrow; params.len()];
                if name == "initialize" {
                    modes[3] = syntax::ast::ParamMode::Consume;
                }
                modes
            },
            // A detached outer buffer needs its own reference to each shared
            // element. Reuse the same implicit clone as a user subscript.
            borrows_result: name == "duplicate" && self.type_store.is_copyable(*element),
            buffer_op: Some((op, *element)),
            name: symbol,
            params: params.into_iter().map(|ty| (symbol, ty)).collect(),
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

//! Standard-library builtin types and intrinsic method declarations.

use super::*;

impl Analyzer {
    fn add_builtin_type(&mut self, name: &str, ty: BuiltinType, builtin: CompositeId) -> Type {
        let ty_id = self.type_store.add(TypeKind::Builtin(ty));
        let new_ty = Type::new(ty_id, SimpleSpan::dummy(self.file_id));
        self.type_store
            .composite_mut(builtin)
            .types
            .insert(Symbol::intern(name), new_ty);
        new_ty
    }

    pub(super) fn add_builtin_method(
        &mut self,
        name: &str,
        params: Vec<(&str, Type)>,
        return_type: Type,
        builtin: CompositeId,
    ) {
        let fn_ty = Rc::new(FunctionType {
            borrows_result: false,
            buffer_op: None,
            params: params
                .into_iter()
                .map(|(name, ty)| Param {
                    name: Symbol::intern(name),
                    ty,
                    mode: ParamMode::Borrow,
                })
                .collect(),
            return_type,
            is_static: true,
            is_pub: true,
            parent: Some(builtin),
            name: Symbol::intern(name),
        });
        self.type_store
            .composite_mut(builtin)
            .methods
            .push((Symbol::intern(name), fn_ty));
    }

    pub(super) fn add_standard_library_builtins(&mut self) {
        let builtin_sy = Symbol::intern("Builtin");
        let builtin = self.type_store.add_composite(SyntaxCompositeType {
            cases: vec![],
            name: builtin_sy,
            fields: vec![],
            methods: vec![],
            types: HashMap::new(),
            conformances: vec![],
            template: None,
        });

        let int64_ty = self.add_builtin_type("Int64", BuiltinType::Int(64), builtin);
        let byte = self.add_builtin_type("UInt8", BuiltinType::Int(8), builtin);
        let float_ty = self.add_builtin_type("Float64", BuiltinType::Float(64), builtin);
        let bool_ty = self.add_builtin_type("Bool", BuiltinType::Bool, builtin);
        let raw_pointer = self.add_builtin_type("RawPointer", BuiltinType::RawPointer, builtin);
        let void = self.add_builtin_type("Void", BuiltinType::Void, builtin);
        self.add_io_builtins(raw_pointer, int64_ty, bool_ty, builtin);

        for (name, params, result) in [
            ("byte_to_int", vec![("byte", byte)], int64_ty),
            ("int_to_byte", vec![("value", int64_ty)], byte),
            ("write_byte", vec![("byte", byte)], void),
            ("test_fail", vec![], void),
            ("int64_not", vec![("value", int64_ty)], int64_ty),
            ("int64_to_float64", vec![("value", int64_ty)], float_ty),
            ("float64_to_int64", vec![("value", float_ty)], int64_ty),
            (
                "bool_eq",
                vec![("arg1", bool_ty), ("arg2", bool_ty)],
                bool_ty,
            ),
            (
                "bool_neq",
                vec![("arg1", bool_ty), ("arg2", bool_ty)],
                bool_ty,
            ),
        ] {
            self.add_builtin_method(name, params, result, builtin);
        }

        for (prefix, param, names, result) in [
            (
                "int64",
                int64_ty,
                &[
                    "add", "sub", "mul", "div", "rem", "and", "or", "xor", "shl", "shr",
                ][..],
                int64_ty,
            ),
            (
                "int64",
                int64_ty,
                &["eq", "ne", "lt", "le", "gt", "ge"][..],
                bool_ty,
            ),
            (
                "float64",
                float_ty,
                &["add", "sub", "mul", "div"][..],
                float_ty,
            ),
            (
                "float64",
                float_ty,
                &["eq", "ne", "lt", "le", "gt", "ge"][..],
                bool_ty,
            ),
        ] {
            for name in names {
                self.add_builtin_method(
                    &format!("{prefix}_{name}"),
                    vec![("a", param), ("b", param)],
                    result,
                    builtin,
                );
            }
        }
        for name in ["abs", "sqrt", "floor", "ceil", "nearest", "trunc"] {
            self.add_builtin_method(
                &format!("float64_{name}"),
                vec![("value", float_ty)],
                float_ty,
                builtin,
            );
        }

        self.symbol_table.add_symbol(
            builtin_sy,
            Binding::Type(Type::new(
                self.type_store.add(TypeKind::Composite(builtin)),
                SimpleSpan::dummy(self.file_id),
            )),
        );
    }
}

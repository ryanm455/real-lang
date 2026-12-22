//! Portable source fixtures exercise the same frontend and object emitter as the CLI.
#[cfg(test)]
mod tests {
    use std::path::Path;
    fn compile(name: &str, dir: &str) -> Result<(), String> {
        let path = Path::new("tests").join(dir).join(format!("{name}.rl"));
        let compiler = cli::compile(&path, None, "none", false, false, false, false, false)
            .map_err(cli::diagnostics)?
            .expect("native compiler");
        let object = compiler.output().map_err(|e| format!("{e:?}"))?;
        assert!(!object.is_empty());
        Ok(())
    }

    macro_rules! passing {
        ($($name:ident),*) => { $(
            #[test]
            fn $name() { compile(stringify!($name), "passing").unwrap(); }
        )* };
    }
    passing!(
        arithmetic_ops,
        array_indexing,
        extern_block_decl,
        extern_fn_decl,
        extern_fn_def,
        fn_calls,
        for_loop,
        function_call,
        function_definition,
        generic_struct,
        if_statement,
        main_hoisting,
        pub_fn_decl,
        pub_fn_def,
        simple_fn_call,
        struct_definition,
        struct_instantiation,
        struct_method_definition,
        type_coercion,
        variable_assignment,
        while_loop
    );

    macro_rules! failing {
        ($name:ident, $message:literal) => {
            #[test]
            fn $name() {
                let error = compile(stringify!($name), "failing").unwrap_err();
                assert!(error.contains($message), "{error}");
            }
        };
    }
    failing!(array_ops, "Type mismatch");
    failing!(pointer_ops, "Unexpected token: Mul");
    failing!(import_statement, "Unexpected token: String");
    failing!(while_loop_break, "break outside a loop");
}

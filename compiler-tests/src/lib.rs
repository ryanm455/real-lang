#[cfg(test)]
mod tests {
    use ariadne::{Color, Label, Report, ReportKind, Source};
    use codegen::compiler::Compiler;
    use semantic::semantic_processing;
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    use syntax::{parse, type_provider::TypeStorage};

    type ReportTy = Report<'static, (&'static str, std::ops::Range<usize>)>;

    fn compile_file(file_path: &Path) -> Result<String, (Source<String>, Vec<ReportTy>)> {
        let file_path_fn: &'static str =
            Box::leak(file_path.display().to_string().into_boxed_str());
        let source = fs::read_to_string(file_path).map_err(|e| {
            (
                Source::from("".to_string()),
                vec![Report::build(ReportKind::Error, (file_path_fn, 0..0))
                    .with_message("Failed to read file")
                    .with_label(
                        Label::new((file_path_fn, 0..0))
                            .with_message(e.to_string())
                            .with_color(Color::Red),
                    )
                    .finish()],
            )
        })?;

        let mut type_storage = TypeStorage::new();

        let (mut ast, new_ty_store) =
            parse(file_path_fn, &source, type_storage).map_err(|r| (Source::from(source.clone()), vec![r]))?;
        type_storage = new_ty_store;

        type_storage = semantic_processing(&mut ast, file_id, type_storage)
            .map_err(|r| (Source::from(source.clone()), r))?;

        let mut compiler = Compiler::new(&"none".to_string(), false, file_id);
        compiler.compile(ast).map_err(|e| {
            (
                Source::from(source),
                vec![Report::build(ReportKind::Error, (file_path_fn, 0..0))
                    .with_message("Failed to read file")
                    .with_label(
                        Label::new((file_path_fn, 0..0))
                            .with_message(format!("Compilation error: {:?}", e))
                            .with_color(Color::Red),
                    )
                    .finish()],
            )
        })?;

        Ok(compiler.emit_ir())
    }

    fn collect_test_files(dir: &Path, filter: Option<&str>) -> Vec<PathBuf> {
        let entries = fs::read_dir(dir)
            .unwrap_or_else(|_| panic!("Missing test directory: {}", dir.display()));

        entries
            .filter_map(|entry| {
                let path = entry.unwrap().path();
                let is_match = path.extension().map_or(false, |ext| ext == "rl")
                    && filter.map_or(true, |f| path.file_stem().unwrap() == f);

                is_match.then_some(path)
            })
            .collect()
    }

    fn process_passing_test(test_path: &Path, update_expected: bool) {
        let test_name = test_path.file_stem().unwrap().to_str().unwrap();
        let clif_path = test_path.with_extension("clif");

        let ir = compile_file(test_path).unwrap_or_else(|e| {
            for err in e.1 {
                err.eprint((test_path.display().to_string().as_str(), e.0.clone()))
                    .unwrap();
            }
            panic!("Test '{test_name}' failed unexpectedly!")
        });

        if update_expected || !clif_path.exists() {
            fs::write(&clif_path, &ir).unwrap();
            println!("Updated expected output for: {test_name}");
        } else {
            let expected_ir = fs::read_to_string(&clif_path)
                .unwrap_or_else(|_| panic!("Missing expected file for test: {test_name}"));
            assert_eq!(ir, expected_ir, "Output mismatch for test: {test_name}");
        }
    }

    fn process_failing_test(test_path: &Path) {
        let test_name = test_path.file_stem().unwrap().to_str().unwrap();
        let result = compile_file(test_path);

        assert!(
            result.is_err(),
            "Test '{test_name}' was expected to fail, but passed"
        );

        let (src, reps) = result.unwrap_err();

        for err in reps {
            err.eprint((test_path.display().to_string().as_str(), src.clone()))
                .unwrap();
        }

        println!("Test '{test_name}' failed as expected with errors",);
    }

    #[test]
    fn run_compiler_tests() {
        let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let update_expected = std::env::var("UPDATE_EXPECTED").is_ok();
        let test_filter = std::env::var("TEST_FILE").ok();
        let filter_str = test_filter.as_deref();

        // validate filter exists if specified
        if let Some(filter) = filter_str {
            let passing_path = tests_dir.join("passing").join(filter).with_extension("rl");
            let failing_path = tests_dir.join("failing").join(filter).with_extension("rl");

            if !passing_path.exists() && !failing_path.exists() {
                panic!("Test file not found for filter: {filter}");
            }
        }

        // process passing tests
        let passing_dir = tests_dir.join("passing");
        for test_path in collect_test_files(&passing_dir, filter_str) {
            process_passing_test(&test_path, update_expected);
        }

        // process failing tests
        let failing_dir = tests_dir.join("failing");
        for test_path in collect_test_files(&failing_dir, filter_str) {
            process_failing_test(&test_path);
        }
    }
}

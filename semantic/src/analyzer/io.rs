//! Compiler-private bridge used only by the standard library's text I/O.
use super::*;

impl Analyzer {
    pub(super) fn add_io_builtins(
        &mut self,
        raw_pointer: Type,
        int64: Type,
        _byte: Type,
        boolean: Type,
        builtin: &Rc<RefCell<SyntaxCompositeType>>,
    ) {
        for (name, parameters, result) in [
            ("io_null", vec![], raw_pointer),
            ("io_is_null", vec![("stream", raw_pointer)], boolean),
            (
                "io_open",
                vec![("path", raw_pointer), ("mode", raw_pointer)],
                raw_pointer,
            ),
            ("io_stdin_byte", vec![], int64),
            (
                "io_write_bytes",
                vec![
                    ("stream", raw_pointer),
                    ("data", raw_pointer),
                    ("len", int64),
                ],
                boolean,
            ),
            (
                "io_write_stdout",
                vec![("data", raw_pointer), ("len", int64)],
                boolean,
            ),
            (
                "io_read_at",
                vec![
                    ("stream", raw_pointer),
                    ("buf", raw_pointer),
                    ("offset", int64),
                    ("cap", int64),
                ],
                int64,
            ),
            ("io_close", vec![("stream", raw_pointer)], boolean),
        ] {
            self.add_builtin_method(name, parameters, result, builtin);
        }
    }

    pub(super) fn can_access_file_storage(&self, span: SimpleSpan) -> bool {
        // Allow access only inside the bundled implementation, not other Real
        // modules or a user file whose path looks like the embedded name.
        span.file_id == FileId::new("<std/io.rl>") && self.type_store.is_stdlib_file(span.file_id)
    }
}

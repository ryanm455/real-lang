fn showLine(value: String?) -> String {
    ret match value {
        some(text) => "line: \(text)",
        none => "end of input",
    };
}

fn showInputError(error: IOError) -> String {
    ret match error {
        invalidUtf8 => "input is not UTF-8",
        invalidPath => "invalid path",
        openFailed => "open failed",
        closed => "file is closed",
        wrongMode => "file mode does not allow this operation",
        readFailed => "read failed",
        writeFailed => "write failed",
        closeFailed => "close failed",
    };
}

print(match readLine() {
    ok(value) => showLine(value),
    err(error) => showInputError(error),
});

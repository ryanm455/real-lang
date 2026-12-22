fn stringify<T: Describable>(value: T) -> String {
    ret value.describe();
}

fn print<T: Describable>(value: T) {
    let text = stringify(value);
    Builtin.io_write_stdout(text.bytes.storage, text.len().value);
    Builtin.write_byte(Builtin.int_to_byte(10));
}

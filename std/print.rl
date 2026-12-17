fn stringify<T: Describable>(value: T) -> String {
    ret value.describe();
}

fn print<T: Describable>(value: T) {
    let text = stringify(value);
    let mut i = 0;
    while i < text.len() {
        Builtin.write_byte(text.bytes[i]);
        i = i + 1;
    }
    Builtin.write_byte(Builtin.int_to_byte(10));
}

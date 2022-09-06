extern fn exit(code: int);

pub fn panic(msg: str) {
    let format: [20]char = "\n\x1B[31mPanic:\x1B[0m\n";

    printf("%s%s\n", format, msg);

    exit(1);
}
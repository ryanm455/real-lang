fn report(error: IOError) -> String {
    ret match error {
        invalidPath => "invalid path",
        openFailed => "open failed",
        closed => "closed",
        wrongMode => "wrong mode",
        readFailed => "read failed",
        writeFailed => "write failed",
        closeFailed => "close failed",
        invalidUtf8 => "invalid UTF-8",
    };
}

fn readOwned(consuming opened: File) -> String {
    let mut file = opened;
    ret match file.readText() {ok(text) => text, err(error) => report(error)};
}

fn writeAndReturnEarly(consuming opened: File) -> String {
    let mut file = opened;
    if true {
        ret match file.writeText("Zoë\u0000😀") {
            ok(count) => "wrote \(count)",
            err(error) => report(error),
        };
    }
    ret "unexpected fallthrough";
}

fn checkClose(consuming opened: File) -> String {
    let mut file = opened;
    print(match file.readText() {ok(text) => "unexpected read", err(error) => report(error)});
    print(match file.close() {ok(_) => "explicit close", err(error) => report(error)});
    ret match file.close() {ok(_) => "unexpected second close", err(error) => report(error)};
}

print(match File.openRead("missing.txt") {ok(file) => "unexpected open", err(error) => report(error)});
print(match File.openWrite("guard\u0000.txt") {ok(file) => "unexpected open", err(error) => report(error)});
print(match File.openWrite("roundtrip.txt") {ok(file) => writeAndReturnEarly(file), err(error) => report(error)});
print(match File.openRead("roundtrip.txt") {ok(file) => readOwned(file), err(error) => report(error)});
print(match File.openRead(".") {ok(file) => readOwned(file), err(error) => report(error)});
print(match File.openRead("invalid.txt") {ok(file) => readOwned(file), err(error) => report(error)});
print(match File.openRead("empty.txt") {ok(file) => "empty=\(readOwned(file).len())", err(error) => report(error)});
print(match File.openWrite("explicit.txt") {ok(file) => checkClose(file), err(error) => report(error)});

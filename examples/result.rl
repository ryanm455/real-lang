enum PortError {
    case missing;
    case outOfRange(Int);
}

fn validatePort(value: Int) -> Result<Int, PortError> {
    if value < 1 || value > 65535 {
        ret Result.err(PortError.outOfRange(value));
    }
    ret Result.ok(value);
}

fn resolvePort(value: Int?) -> Result<Int, PortError> {
    ret match value {
        some(port) => validatePort(port),
        none => Result.err(PortError.missing()),
    };
}

fn describePort(value: Int?) -> String {
    ret match resolvePort(value) {
        ok(port) => "listening on \(port)",
        err(error) => match error {
            missing => "port missing",
            outOfRange(port) => "invalid port \(port)",
        },
    };
}

print(describePort(Optional.some(8080)));
print(describePort(Optional.some(0)));
print(describePort(Optional.none()));

// std/bool.rl

struct String: ExpressibleByStringLiteral {
    let value: Builtin.Int64;

    pub fn init(value: Builtin.Int64) -> String {
        ret new String { value: value };
    }
}

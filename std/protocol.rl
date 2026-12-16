// std/protocol.rl

protocol ExpressibleByIntegerLiteral {
    fn init(value: Builtin.Int64) -> Self;
}


protocol ExpressibleByBooleanLiteral {
    fn init(value: Builtin.Bool) -> Self;
}

protocol ExpressibleByStringLiteral {
    fn init(value: Builtin.Int64) -> Self;
}

protocol Collection {
    type Element;

    fn [](self: Self, index: Int) -> Element;
}

protocol Drop {
    fn drop(self: Self) -> Nil;
}
// Structural marker. The compiler proves this from the stored fields.
protocol Copyable {}

protocol ExpressibleByIntegerLiteral {
    fn init(value: Int) -> Self;
}

protocol ExpressibleByBooleanLiteral {
    fn init(value: Bool) -> Self;
}

protocol ExpressibleByStringLiteral {
    type Storage;
}

protocol Collection {
    type Element;

    fn [](self: Self, index: Int) -> Element;
}

protocol Drop {
    fn drop(self: Self) -> Nil;
}
// The compiler initializes contiguous storage for Array literals.
protocol ExpressibleByArrayLiteral {
    type Element;
}

protocol Equatable {
    fn ==(self: Self, other: Self) -> Bool;
    fn !=(self: Self, other: Self) -> Bool;
}

protocol Comparable {
    fn <(self: Self, other: Self) -> Bool;
    fn <=(self: Self, other: Self) -> Bool;
    fn >(self: Self, other: Self) -> Bool;
    fn >=(self: Self, other: Self) -> Bool;
}

protocol Describable {
    fn describe(self: Self) -> String;
}

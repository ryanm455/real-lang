// Structural marker. The compiler proves this from the stored fields.
protocol Copyable {}

protocol ExpressibleByIntegerLiteral {
    fn init(value: Int) -> Self;
}

protocol ExpressibleByFloatLiteral {
    fn init(value: Float) -> Self;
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

// hasNext must not advance the iterator. next consumes one element and
// may only be called after hasNext returns true on the same state.
protocol Iterator {
    type Element;

    fn hasNext(self: Self) -> Bool;
    fn next(mut self: Self) -> Element;
}

protocol Iterable {
    type Element;
    type Iter;

    fn makeIterator(self: Self) -> Iter;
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

// Equal keys must have equal hashes; collisions are allowed.
protocol Hashable {
    fn hash(self: Self) -> Int;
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

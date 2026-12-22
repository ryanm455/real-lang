// Traverse by borrowing an element rather than copying the input array or
// requiring Copyable for map/reduce. Only filter copies retained elements.
pub fn map<T, U>(values: Array<T>, transform: fn(T) -> U) -> Array<U> {
    let mut output: Array<U> = [];
    let mut index = 0;
    while index < values.len() {
        output.append(transform(values[index]));
        index = index + 1;
    }
    ret output;
}

pub fn filter<T: Copyable>(values: Array<T>, predicate: fn(T) -> Bool) -> Array<T> {
    let mut output: Array<T> = [];
    let mut index = 0;
    while index < values.len() {
        if predicate(values[index]) {
            output.append(values[index]);
        }
        index = index + 1;
    }
    ret output;
}

pub fn reduce<T, U>(values: Array<T>, consuming initial: U, combine: fn(U, T) -> U) -> U {
    let mut accumulator = initial;
    let mut index = 0;
    while index < values.len() {
        accumulator = combine(accumulator, values[index]);
        index = index + 1;
    }
    ret accumulator;
}

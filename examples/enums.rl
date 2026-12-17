enum Lookup<T> {
    case found(T);
    case missing;
    case failed(String);
}

fn value<T: Copyable>(lookup: Lookup<T>) -> T? {
    ret match lookup {
        found(item) => Optional.some(item),
        missing => Optional.none(),
        failed(message) => Optional.none(),
    };
}

fn greet(name: String?) {
    print(match name {
        some(text) => "Hello, \(text)!",
        none => "Hello, stranger!",
    });
}

let user = Lookup.found("Zoë");
greet(value(user));
greet(Optional.none());

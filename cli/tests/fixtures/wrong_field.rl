struct Box<T> { let value: T; }
let bad = new Box::<Int> { value: true };

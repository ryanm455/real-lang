struct Box<T> {
    let value: T;
}

let number: Box<Int> = new Box::<Int> { value: 42 };
let flag: Box<Bool> = new Box::<Bool> { value: true };
let increment: Int = 1;
let sum: Int = number.value + increment;
let enabled: Bool = flag.value;

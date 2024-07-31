extern fn printf();

fn val(): int {
    ret 3;
}

let two: int = val();

while true {
    4 * 2;
    break;
}

print(two);

two = 2;

print(two);

for let i = 0; i < 10; i = i + 1 {
    print("Hello", i);
}

fn add(one: int, two: int): int {
    ret one + two;
}

fn hello(hi: int): int {
    let t = "Hello";
    let test: []int = [23, 43];

    let o = add(test[0], test[1]);
    ret add(o, hi);
}
fn take_int(val: Int) -> Int {
    ret val + 1;
}

pub fn test_fn_call() -> Int {
    ret take_int(5);
}

let x: Int = 5;
let y: Int = 10;
let z = x + y;
let a = z + 2;
let b = 3 + a;
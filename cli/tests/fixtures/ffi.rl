struct Flags {
    let first: Bool;
    let second: Bool;
}
struct Padded {
    let flags: Flags;
    let count: Int;
}
struct Reading {
    let flags: Flags;
    let value: Float;
}
struct SingleFloat { let value: Float; }
struct SingleBool { let value: Bool; }
extern fn c_scalar_wrappers(value: SingleFloat, flag: SingleBool) -> SingleFloat;
extern fn c_check_padded(value: Padded) -> Bool;
extern fn c_make_reading(value: Float) -> Reading;
extern fn c_check_reading(value: Reading) -> Bool;
extern fn c_spill_scalars(value: Reading, a: Int, b: Int, c: Int, d: Int, e: Int, f: Int, g: Int) -> Bool;
extern fn c_shift_pair(value: (Float, Float)) -> (Float, Float);
extern fn c_test_real_exports() -> Bool;

extern fn real_raise_reading(value: Reading, delta: Float) -> Reading {
    ret new Reading {
        flags: new Flags { first: value.flags.second, second: value.flags.first },
        value: value.value + delta
    };
}

extern fn real_swap(value: (Float, Int)) -> (Int, Float) {
    ret (value.1 + 2, value.0 * 2.0);
}

extern fn real_count(value: Padded) -> Padded {
    ret new Padded { flags: value.flags, count: value.count + 3 };
}

extern fn real_scalar_wrapper(flag: SingleBool) -> SingleBool {
    ret new SingleBool { value: !flag.value };
}

let single = c_scalar_wrappers(new SingleFloat { value: 2.25 }, new SingleBool { value: true });
print(single.value == 4.5);
let flags = new Flags { first: true, second: false };
let padded = new Padded { flags: flags, count: -9007199254740993 };
print(c_check_padded(padded));
let reading = c_make_reading(3.5);
print(!reading.flags.first && reading.flags.second && reading.value == 3.5);
print(c_check_reading(reading));
print(c_spill_scalars(reading, 1, 2, 3, 4, 5, 6, 7));
fn shift_pair(value: (Float, Float)) -> (Float, Float) { ret c_shift_pair(value); }
let wrapped: fn((Float, Float)) -> (Float, Float) = shift_pair;
let answer = wrapped((2.25, -4.5));
print(answer.0 == -3.5 && answer.1 == 1.25);
fn captured_shift(offset: Float) -> fn((Float, Float)) -> (Float, Float) {
    ret fn(value) { ret c_shift_pair((value.0 + offset, value.1)); };
}
let captured_answer = captured_shift(1.0)((2.25, -4.5));
print(captured_answer.0 == -3.5 && captured_answer.1 == 2.25);
print(c_test_real_exports());

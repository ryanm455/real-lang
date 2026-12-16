// test.rl
// A simple program to test Int and binary operations

let a: Int = 10;
let b: Int = 20;
let c = a + b; // This should desugar to a.plus(b)

// You might want to add a print statement here later to see the result,
// but for now, we're just testing compilation.


let a: Bool = true;
let b = false;

if a != b {
    let test = 3;
    let test2 = 23 + test;
    test2 + 2;
} else {
    45;
}

let t: (Int, Int) = (23, 25);
let test = t.0;

// let test2: String = "test12";

let t = true;

if t {
    23;
}

// TODO! Implement "lookback" for unknown types e.g. 
let c = false;

if c {
    // both c and in the if they are both wrapped with new Bool {}, when in if c it is coerced into a Bool it should be the let c instead as it is unresolved too.
}

// another example:
let t123: (Int, Int) = (23, 25);
let test123: Int = t123.0;

let forty: Int = 40;
let fortyTwo: Int = forty;

// possible solution (probably too complex)
// implement a tree almost, allowing you to look back at the nodes and set the appropriate types based on one known

// how to implement destructors in this language. before calling exit_scope iterate through everything allocated in this scope and if they are a composite instance call the drop method on it.
// then we can implement arrays (:
// then we can add generics, then we can add Strings
// when we do enums make sure enums have methods and destructor like Swift and Rust.
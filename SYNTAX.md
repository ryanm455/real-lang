# Current Syntax
The syntax will change **a lot** in the future.
- [Variables](#variables)
- [Typing](#typing)
- [Functions](#functions)
- [Iteration](#iteration)
- [Imports](#imports)
- [Pointers and References](#pointers-and-references)
- [Exposing to C and using C functions](#exposing-to-c-and-using-c-functions)

## Variables

Variables can be assigned using
```
let hello = "World";
```

They can also be given an optional type e.g.
```
let hello: str = "World";
```

## Typing
There are 5 types
- bool
- int
- float
- str
- char

## Functions
Functions can be declared:
```
fn function_name() {
    printf("Hello!");
}
```
Can be called:
```
function_name()
```
Functions can have arguments:
```
fn function_with_args(name: str, number: int) {
    printf("Name: %s, Number: %i", name, number);
}
```
You can return values from functions as well specifing the type in the function prototype:
```
fn get_name(): str {
    ret "John";
}
```

## Iteration
While loops
```
let i = 0;
while i < 10 {
    let i = i + 1;
}
```

For loops
```
for let i = 0; i < 4; i = i + 1 {
       printf("%i\n", i);
}
```

## Imports
Importing and using file:
```
import "std/input.rl" as input;

fn main(): int {
    input.alert("Hello!");

    ret 0;
}
```

Exposing a function or variable in a file by adding ```pub```.
```
pub let can_see = false;

pub fn say_hello() {
   printf("Hello from import!\n");
}
```

## Pointers and References
```
fn main() {
    // Simple example
    let foo: int = 45;

    printf("foo: %i\n", foo);

    let bar: *int = &foo;

    *bar = 34;

    printf("foo: %i\n", foo);
    printf("bar: %i\n", *bar);

    // Array example

    let arr: []int = [34, 4, 4];

    let ref: *[]int = &arr;

    printf("2: %i\n", arr[1]);
    (*ref)[1] = 23;
    printf("2: %i\n", arr[1]);
}
```

## Exposing to C and using C functions
The types in their C form are
- bool -> bool
- int -> i64
- float -> f64
- str -> u8[]
- char -> u8

Functions can be exposed using
```
extern fn test(hello: str): str {
    ret hello;
}
```
C Functions can be used using
```
extern fn getchar(): char;
extern fn tolower(input: char): char;
```
Importing .c / .cpp files
```
import "./c_file.c";

extern fn c_function();
```
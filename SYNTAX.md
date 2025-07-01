# Current Syntax

The syntax will change **a lot** in the future.

- [Variables](#variables)
- [Arithmetic](#arithmetic)
- [Typing](#typing)
- [Functions](#functions)
- [Control Statements](#control-statements)
- [Iteration](#iteration)
- [Imports](#imports)
- [Pointers and References](#pointers-and-references)
- [Exposing to C and using C functions](#exposing-to-c-and-using-c-functions)
- [Structs](#structs)

## Variables

Variables can be assigned using

```
let hello = "World";
```

They can also be given an optional type e.g.

```
let hello: string = "World";
```

## Arithmetic

Basic arithmetic possible

```
let result = 23 * -65;
let result2 = -13.2 / 5.5;
```

### Operations

- \*
- /
- \+
- \-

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
fn function_with_args(name: string, number: int) {
    printf("Name: %s, Number: %i", name, number);
}
```

You can return values from functions using ```ret``` statement as well specifying the type in the function prototype:

```
fn get_name() -> str {
    ret "John";
}
```

## Control Statements

If statement

```
if true {
    // code
}
```

If-else statement

```
if false {
    // code
} else {
    // code
}
```

If-else if-else

```
if false {
    // code
} else if false {
    // code
} else if true {
    // code
} else {
    // code
}
```

Ternary operator

```
let test: int = if false then 23 else 56;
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

Break from loops using ```break``` statement and continue to the next iteration using ```continue``` statement.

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
- string -> u8[]
- char -> u8

Exposing functions:

```
extern fn test(hello: string): string {
    ret hello;
}
```

C Functions can be used using:

```
extern fn getchar(): char;
extern fn tolower(input: char): char;
```

If the C function uses variadic arguments:

```
extern fn printf(...str);
```

Importing .c / .cpp files (removed)

```
import "./c_file.c";

extern fn c_function();
```

## Structs

```
struct Int {
    let value: int = 0;
    let value2: int;

    fn test(self: Self) -> nil {
        self.value = 23;
        ret;
    }
}
```

```
let foo: Int = new Int { value2: 23 };
let bar: Int = new Int { value: 2, value2: 23 };
```

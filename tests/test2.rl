import "./tests/test.rl" as test;
import "std/input.rl" as input;

let hello: str = "hi";

fn test(): *int {
    let twelve = 12;

    let t: *int = &twelve;

    printf("%i\n", *t);

    *t = 34;

    printf("%i\n", twelve);

    ret t;
}

fn main(): int {
    let tw = test();
    printf("%i\n", tw[0]);

    let foo: int = 45;

    printf("foo: %i\n", foo);

    let bar: *int = &foo;

    *bar = 34;

    printf("foo: %i\n", foo);
    //printf("bar: %i\n", *bar);

    let arr: []int = [34, 4, 4];

    printf("2: %i\n", arr[1]);
    arr[1] = 23;
    printf("2: %i\n", arr[1]);


    let arr: []int = [34, 4, 4];

    let doo: *[]int = &arr;

    printf("2: %i\n", arr[1]);
    (*doo)[1] = 23;
    printf("2: %i\n", arr[1]);


    printf("Global: %s\n", hello);
    hello = "hello";
    printf("Global: %s\n", hello);

    printf("Global from test: %i\n", test.is_testing);
    test.is_testing = false;
    printf("Global from test: %i\n", test.is_testing);

    test.say_hello();

    let name = input.input("Hello, what is your name? ");
    printf("Hello, %s\n", name);

    input.alert("Big problem");

    let likes_water: bool = input.confirm("Do you like water?");
    let likes_sprite: bool = input.confirm("Do you like sprite?");

    let t: int = if true then 23 else 89;

    printf("Output of t is %i\n", t);

    printf(if likes_water && likes_sprite then "They like both water and sprite!\n" else if likes_water || likes_sprite then "They like either water and sprite!\n" else "Doesn't like either!\n");

    ret 0;
}
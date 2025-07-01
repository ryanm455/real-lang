extern fn printf(one: string, two: int);

fn main() -> int {
    let twelve = 12;
    let t: *int = &twelve;
    printf("%i\n", *t);
    *t = 34;
    printf("%i\n", twelve);
    ret 0;
}
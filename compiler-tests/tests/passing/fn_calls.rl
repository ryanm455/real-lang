extern fn hey();
extern fn printf(one: string);

fn main() -> int {
    hey();
    printf("Test!");
    ret 0;
}
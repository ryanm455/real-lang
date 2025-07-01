extern fn printf(one: string, two: int);

fn main() -> int {
    let arr: []int = [34, 4, 4];
    printf("2: %i\n", arr[1]);
    arr[1] = 23;
    printf("2: %i\n", arr[1]);
    ret 0;
}
extern fn printf();

fn val() -> int {
    ret 3;
}

fn main() -> int {
    let two: int = val();
    ret 0;
}
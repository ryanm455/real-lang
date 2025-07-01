struct Int {
    let value: int = 0;
}
fn main() -> int {
   let count: Int = new Int { };
   while count.value <= 3 {
       count.value = count.value + 1;
   }
   ret 0;
}
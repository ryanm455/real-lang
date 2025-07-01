struct Int {
    let value: int = 0;
}
fn main() -> int {
   for let i = new Int { value: 0 }; i.value < 4; i.value = i.value + 1 {
       let test = 12 * i.value;
   }
   ret 0;
}
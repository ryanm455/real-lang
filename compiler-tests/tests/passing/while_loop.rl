struct Int {
    let value: RawInt = 0;
}
fn main() -> RawInt {
   let count: Int = new Int { };
   while count.value <= 3 {
       count.value = count.value + 1;
   }
   ret 0;
}
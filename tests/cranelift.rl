struct Int<T> {
    let value: T;
}


fn main<T, R>(): int {
   let count: int = 0;

   while count <= 3 {
       count = count + 1;
   }

   for let i = 0; i < 4; i = i + 1 {
       let test = 12 * i;
   }

   ret 0;
}
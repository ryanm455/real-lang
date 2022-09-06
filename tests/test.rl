import "std/input.rl" as input;

pub let is_testing = true;

fn main(): int {
   let count: int = 0;

   while count <= 3 {
       printf("%i %d\n", count, count < 3);

       count = count + 1;
   }

   for let i = 0; i < 4; i = i + 1 {
       printf("%i\n", i);
   }
   
   input.alert("Hey!");

   ret 0;
}

pub fn say_hello() {
   printf("Hello from import!\n");
}

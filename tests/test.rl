import "std/input.rl" as input;

pub let is_testing = true;

fn main(): int {
    printf("res %i\n", 23 * -65);
    printf("res %f\n", -65.2 / 23.5);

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

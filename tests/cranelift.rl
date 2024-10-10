extern fn printf(one: string);

struct Int {
    let value: int = 0;

    fn test(self: Self) -> nil {
        self.value = 23;

        printf("Test");
        ret;
    }
}

let test123: Int = new Int { value: 2 };

let globalStr = "test";

fn main() -> int {
type Int2 = Int;
    fn testing() {
        test123.value = 32;
        test123.value = 2;
        ret;
    }

   let count: Int2 = new Int { };

   while count.value <= 3 {
       count.value = count.value + 1;
   }

   for let i = new Int { value: 0 }; i.value < 4; i.value = i.value + 1 {
       let test = 12 * i.value;
   }

    let character: char = "test"[0];

    globalStr[2];

   count.test();

   printf("Hey");

   ret 0;
}

main();
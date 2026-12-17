enum Flag { case on; case off; }
enum Mixed { case text(String); case number(Int); case absent; }
enum Either<L, R> { case left(L); case right(R); }
struct Wrapper { let flag: Bool; let item: Mixed; }

fn render(item: Mixed) -> String {
    ret match item {
        absent => "-",
        number(n) => n.describe(),
        text(s) => s,
    };
}

print(sizeOf::<Flag>());
print(sizeOf::<Bool?>());
print(sizeOf::<Int?>());
print(sizeOf::<Mixed>());
print(sizeOf::<Wrapper>());
let pair: Either<Int, String> = Either.right("abc");
print(match pair { right(s) => s.len(), left(n) => n });
let nested: Int?? = Optional.some(Optional.none());
print(match nested {
    some(inner) => match inner { some(i) => i, none => 42 },
    none => 0,
});

let a = [Mixed.text("real"), Mixed.number(123), Mixed.absent()];
let mut b = a;
b[0] = Mixed.absent();
b[1] = Mixed.text("copy");
let mut i = 0;
while i < a.len() {
    print("\(render(a[i]))/\(render(b[i]))");
    i = i + 1;
}
let w = new Wrapper { flag: true, item: Mixed.text("kept") };
let copy = w;
print(render(copy.item));

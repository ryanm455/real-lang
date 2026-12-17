print("");
print("π" + "😀");
print(0 - 42);
print(true);
print(new User { name: "李", age: 43 });
print("a\u0000b");
print("literal \\(x) and \"quote\"\t\nend");
print("nested \("x\((1 + 2) * 3)")\(false)");
let text = "Aé€😀e\u0301";
let points = text.scalars();
print("\(text.len()) bytes, \(points.len()) scalars");
let mut i = 0;
while i < points.len() {
    print(points[i]);
    i = i + 1;
}
print(text.byte(1));
print("a" + "" == "" + "a");
print("é" != "e\u0301");
let original = "name";
let extended = original + "!";
print(original);
print(extended);

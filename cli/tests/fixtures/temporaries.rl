struct Watch: Drop, Describable {
    let name: String;
    pub fn describe(self: Self) -> String { ret self.name; }
    fn drop(self: Self) { print("drop \(self.name)"); }
}

fn make(name: String) -> Watch {
    print("make \(name)");
    ret new Watch { name: name };
}

fn pair(a: Watch, b: Watch) -> String {
    ret "\(a) and \(b)";
}

print(pair(make("first"), make("second")));
let mut i = 0;
while "\(i)" != "3" {
    print("\(i)");
    i = i + 1;
}

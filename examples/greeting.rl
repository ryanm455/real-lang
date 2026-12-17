struct User: Describable {
    let name: String;
    let age: Int;

    pub fn describe(self: Self) -> String {
        ret "\(self.name) (\(self.age))";
    }
}

let user = new User { name: "Zoë", age: 29 };
print("Hello, \(user)!");

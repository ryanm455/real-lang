struct User {
    let name: String;
    let age: Int;
}

fn greetAdults(users: Array<User>) {
    for user in users {
        if user.age >= 18 {
            print("Hello, \(user.name)!");
        }
    }
}

let empty: Array<User> = [];
greetAdults(empty);

let users = [
    new User { name: "Ada", age: 36 },
    new User { name: "Lin", age: 17 },
    new User { name: "Zoë", age: 18 },
];
greetAdults(users);

struct Resource: Drop {
    let id: Int;
    fn drop(self: Self) { print("drop \(self.id)"); }
}

fn make(n: Int) -> Resource? {
    ret Optional.some(new Resource { id: n });
}

fn take(consuming item: Resource?) -> Resource {
    ret match consuming item {
        some(r) => r,
        none => new Resource { id: 0 },
    };
}

fn inspect(item: Resource?) -> Int {
    ret match item { some(r) => r.id, none => 0 };
}

let first = make(1);
print(inspect(first));
let moved = first;
let resource = take(moved);
print(resource.id);
let mut second = make(2);
second = Optional.none();
print(inspect(second));
print(match make(3) { some(r) => r.id, none => 0 });
let nested = Optional.some(make(4));
let mut items = [make(5), Optional.none::<Resource>()];
items[0] = make(6);

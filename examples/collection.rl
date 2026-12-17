struct Constant<T: Copyable>: Collection {
    let value: T;
    type Element = T;

    pub fn [](self: Constant<T>, index: Int) -> Element {
        ret self.value;
    }
}

fn first<C: Collection<Element: Copyable>>(items: C) -> C.Element {
    ret items[0];
}

let numbers = new Constant { value: 43 };
let flags = new Constant { value: true };
let number = first(numbers);
let flag = first(flags);

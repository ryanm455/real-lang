protocol Named {
    fn name(self: Self) -> String;
}

struct Note: Named {
    let title: String;
    pub fn name(self: Self) -> String { ret self.title; }
}

fn duplicate<T: Copyable>(value: T) -> T {
    ret value;
}

fn namedCopy<T: Named + Copyable>(value: T) -> T {
    let title = value.name();
    ret duplicate(value);
}

let original = new Note { title: "Draft" };
let saved = namedCopy(original);
let titles = [original.name(), saved.name()];
let labels = duplicate(titles);

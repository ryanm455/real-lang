protocol Score {
    fn score(self: Self) -> Int;
}

struct Point: Score {
    let n: Int;
    pub fn score(self: Self) -> Int { ret self.n; }
}

struct Box<T> {
    let value: T;

    impl Score where T: Score {
        pub fn score(self: Self) -> Int { ret self.value.score(); }
    }
}

fn firstScore<C: Collection<Element: Score + Copyable>>(items: C) -> Int {
    let first = items[0];
    ret first.score();
}

fn forward<T: Score + Copyable>(items: Array<T>) -> Int {
    ret firstScore(items);
}

let point = new Point { n: 43 };
let boxes = [new Box { value: new Box { value: point } }];
let answer = forward(boxes);

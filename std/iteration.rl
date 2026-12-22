// These generic adapters make compiler-generated calls check nominal
// conformances, rather than accepting incidental matching method names.
fn Builtin_iteratorFor<C: Iterable>(source: C) -> C.Iter {
    ret source.makeIterator();
}

fn Builtin_iteratorHasNext<I: Iterator>(iterator: I) -> Bool {
    ret iterator.hasNext();
}

fn Builtin_iteratorNext<I: Iterator>(mut iterator: I) -> I.Element {
    ret iterator.next();
}

struct ArrayIterator<T> {
    type Element = T;
    let array: Array<T>;
    let mut index: Int;

    impl Iterator where T: Copyable {
        pub fn hasNext(self: Self) -> Bool { ret self.index < self.array.len(); }

        pub fn next(mut self: Self) -> Element {
            let element = self.array[self.index];
            self.index = self.index + 1;
            ret element;
        }
    }
}

struct IntRange: Iterable {
    type Element = Int;
    type Iter = IntRangeIterator;
    let start: Int;
    let end: Int;

    pub fn makeIterator(self: Self) -> Iter {
        ret new IntRangeIterator { current: self.start, end: self.end };
    }
}

struct IntRangeIterator: Iterator {
    type Element = Int;
    let mut current: Int;
    let end: Int;

    pub fn hasNext(self: Self) -> Bool { ret self.current < self.end; }

    pub fn next(mut self: Self) -> Element {
        let current = self.current;
        self.current = self.current + 1;
        ret current;
    }
}

pub fn range(start: Int, end: Int) -> IntRange {
    ret new IntRange { start: start, end: end };
}

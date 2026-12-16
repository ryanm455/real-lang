protocol Read {
    fn read(self: Self) -> Int;
}

struct Sample: Read {
    let n: Int;
    pub fn read(self: Sample) -> Int { ret self.n; }
}

fn read<T: Read>(value: T) -> Int {
    ret value.read();
}

let sample = new Sample { n: 43 };
let inferred = read(sample);
let explicit = read::<Sample>(sample);

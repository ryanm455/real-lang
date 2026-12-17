struct Pair<A: Copyable, B: Copyable> {
    let mut left: A;
    let mut right: B;
    pub fn reverse(self: Self) -> Pair<B,A> {
        ret new Pair { left: self.right, right: self.left };
    }
}
fn make(n: Int) -> Pair<Int,Bool> {
    ret new Pair { right: true, left: n };
}
fn adjust(p: Pair<Int,Bool>) -> Pair<Int,Bool> {
    let mut copy = p;
    copy.left = copy.left + 1;
    ret copy;
}
let p = make(42);
let q = adjust(p);
let r = q.reverse();

// Native runner test entries report a failing assertion as a nonzero exit.
fn testAssert<T: Describable>(condition: Bool, message: T) {
    if !condition {
        print("assertion failed: \(message)");
        Builtin.test_fail();
    }
}

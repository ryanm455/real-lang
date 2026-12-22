// The two copies share storage until one is written. Each inner iteration
// snapshots the edited array while the original retains its pre-edit value.
fn workload(rounds: Int) -> Int {
    let mut checksum = 0;
    for i in range(0, rounds) {
        let mut values = [i, i + 1, i + 2, i + 3];
        let original = values;
        values[0] = i + 4;
        for n in values {
            checksum = checksum + n;
        }
        checksum = checksum + original[0];
    }
    ret checksum;
}
print(workload(200000));

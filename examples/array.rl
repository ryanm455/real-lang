fn numbers() -> Array<Int> {
    let empty: Array<Int> = [];
    let one = empty.push(41);
    let two = one.push(43);
    ret two.clone();
}

let values = numbers();
let answer = values[1];
let flags = [false, true];
let enabled = flags[1];

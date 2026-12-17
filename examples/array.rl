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

fn extend(mut items: Array<String>, consuming word: String) {
    items.append(word);
}

let mut names = ["Ada"];
names.reserve(8);
let original = names;
extend(names, "Grace");
names[0] = "Lin";
let length = names[1].len();
let unchanged = original[0];

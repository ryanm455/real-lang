struct Note {
    let mut title: String;
    let mut scores: Array<Int>;
}

let original = new Note { title: "Draft", scores: [41, 42] };
let mut edited = original;
edited.title = "Final";
edited.scores.append(43);

// The original still has its title and two scores.
let oldTitle = original.title;
let oldCount = original.scores.len();

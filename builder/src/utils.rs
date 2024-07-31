pub fn indent(s: String) -> String {
    s.trim_end()
        .split("\n")
        .map(|s| format!("\t{}", s))
        .collect::<Vec<String>>()
        .join("\n")
}

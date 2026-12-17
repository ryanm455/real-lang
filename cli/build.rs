// Embed the bundled library so a compiler binary works outside the checkout.
use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=../std");
    let mut sources = fs::read_dir("../std")?
        .map(|e| e.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    sources.sort();
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("stdlib.rs");
    let mut output = fs::File::create(dest)?;
    writeln!(output, "const STDLIB: &[(&str, &str)] = &[")?;
    for path in sources {
        if path.is_file() && path.extension().is_some_and(|ext| ext == "rl") {
            let name = path.file_name().unwrap().to_string_lossy();
            writeln!(
                output,
                "({:?},include_str!({:?})),",
                format!("<std/{name}>"),
                path.canonicalize()?
            )?;
        }
    }
    writeln!(output, "];")
}

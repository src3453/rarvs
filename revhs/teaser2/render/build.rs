//! reVHS のデモ番組 (`revhs/host/src/programs.rs`) を、そのまま借りてくる。
use std::{env, fs, path::Path};

fn main() {
    let host = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../host");
    let out = env::var("OUT_DIR").unwrap();
    let out = Path::new(&out);
    let read = |p: &str| {
        let p = host.join(p);
        println!("cargo::rerun-if-changed={}", p.display());
        fs::read_to_string(p).unwrap()
    };
    let assets = host.canonicalize().unwrap().join("assets/music").to_string_lossy().replace(r"\\?\", "").replace('\\', "/");
    // 頭の `//!` は、`include!` した先では使えない
    let strip = |s: String| s.lines().filter(|l| !l.starts_with("//!")).collect::<Vec<_>>().join("\n");
    let music = strip(read("src/programs/music.rs")).replace("../../assets/music", &assets);
    let programs = strip(read("src/programs.rs")).replace("mod music;", &format!("mod music {{\n{music}\n}}"));
    fs::write(out.join("programs.rs"), programs).unwrap();
}

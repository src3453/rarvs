//! 画面のファイル (`revhs/web/dist`) を実行ファイルに埋め込む。まだビルドされていなければ空のまま通す

use std::fmt::Write;
use std::path::{Path, PathBuf};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { collect(&p, out) } else { out.push(p) }
    }
}

fn main() {
    static_vcruntime::metabuild();
    let dist = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../web/dist");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", dist.display());
    let mut files = Vec::new();
    collect(&dist, &mut files);
    files.sort();
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for f in &files {
        let name = f.strip_prefix(&dist).unwrap().to_str().unwrap().replace('\\', "/");
        writeln!(code, "({name:?}, include_bytes!({:?})),", f.to_str().unwrap()).unwrap();
    }
    code += "];\n";
    std::fs::write(PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("web.rs"), code).unwrap();
}

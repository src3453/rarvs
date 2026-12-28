fn main() {
    // tauri-build はアイコンの変更を監視しないため、差し替えても exe に古い画像が残る。
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}

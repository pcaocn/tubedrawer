fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        if !tauri_build::is_dev() {
            // Re-embed Vite assets on incremental builds after a frontend-only edit.
            println!("cargo:rerun-if-changed=../dist");
        }
        tauri_build::build();
    }
}

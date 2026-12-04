#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(target_os = "macos")]
mod desktop;
#[cfg(target_os = "macos")]
fn main() {
    desktop::run();
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("TubeDrawer targets Apple Silicon Macs.");
}

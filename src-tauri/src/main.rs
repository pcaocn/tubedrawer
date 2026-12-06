#[cfg(target_os = "macos")]
mod desktop;
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--worker") {
        if let Err(error) = tubedrawer::ytdlp::run(&args[1..]) {
            println!("{}", serde_json::json!({"kind":"error","message":error}));
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "macos")]
    desktop::run();
    #[cfg(not(target_os = "macos"))]
    eprintln!("TubeDrawer targets Apple Silicon Macs.");
}

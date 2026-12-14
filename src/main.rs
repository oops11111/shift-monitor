mod cli;
mod config;
// Unsupported targets retain the shared core without a native controller.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod ddc;
mod desktop;
mod platform;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(cli::run(&args));
}

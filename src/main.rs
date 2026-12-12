// Many items are only used by later milestones (tray, hotkeys, other platforms).
// Remove this once M4/M5 land.
#![allow(dead_code)]

mod cli;
mod ddc;
mod platform;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(cli::run(&args));
}

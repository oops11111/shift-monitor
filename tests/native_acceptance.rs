//! Native menu and application-event lifecycle acceptance runs on the process main thread.
//! AppKit forbids creating menus on the ordinary Rust test harness's worker threads.
#![allow(dead_code)]
// The shared source includes unit-test modules; this executable uses its own main-thread harness.
#![allow(unused_imports)]

#[path = "../src/config.rs"]
mod config;
#[path = "../src/ddc/mod.rs"]
mod ddc;
#[path = "../src/desktop.rs"]
mod desktop;
#[path = "../src/platform/mod.rs"]
mod platform;

fn main() {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        let done = Arc::new(AtomicBool::new(false));
        let watchdog_done = done.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(30));
            if !watchdog_done.load(Ordering::SeqCst) {
                eprintln!(
                    "native acceptance FAILED: resident lifecycle did not finish within 30 seconds"
                );
                std::process::exit(1);
            }
        });
        desktop::native_acceptance();
        done.store(true, Ordering::SeqCst);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    println!("native acceptance: unsupported platform; not executed");
}

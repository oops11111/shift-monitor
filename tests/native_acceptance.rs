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

#[cfg(windows)]
fn windows_hotkey_resource_lifecycle() {
    use global_hotkey::{
        hotkey::{Code, HotKey, Modifiers},
        GlobalHotKeyManager,
    };

    // Explicit RAII cleanup also runs if an assertion unwinds after registration.
    struct Registration {
        manager: GlobalHotKeyManager,
        registered: Option<HotKey>,
    }
    impl Registration {
        fn new() -> Self {
            Self {
                manager: GlobalHotKeyManager::new().expect("create native hotkey manager"),
                registered: None,
            }
        }
        fn register(&mut self, key: HotKey) -> global_hotkey::Result<()> {
            self.manager.register(key)?;
            self.registered = Some(key);
            Ok(())
        }
        fn unregister(&mut self) {
            let key = self.registered.expect("owned registration");
            self.manager
                .unregister(key)
                .expect("release native hotkey registration");
            self.registered = None;
        }
    }
    impl Drop for Registration {
        fn drop(&mut self) {
            if let Some(key) = self.registered.take() {
                let _ = self.manager.unregister(key);
            }
        }
    }

    let key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::F24);
    let mut first = Registration::new();
    let mut second = Registration::new();
    first
        .register(key)
        .expect("reserve spare Control+Alt+F24 for acceptance");
    assert!(
        matches!(
            second.register(key),
            Err(global_hotkey::Error::AlreadyRegistered(_))
        ),
        "Windows must reject a second manager owning the same shortcut"
    );
    first.unregister();
    second
        .register(key)
        .expect("a released shortcut can be registered by another manager");
    drop(second); // Verify RAII cleanup, rather than only explicit unregister.
    first
        .register(key)
        .expect("RAII cleanup must release the shortcut for reuse");
    first.unregister();
    println!("native acceptance: Windows hotkey register/conflict/unregister/re-register and RAII release passed; no keypress was injected");
}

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
        #[cfg(windows)]
        windows_hotkey_resource_lifecycle();
        desktop::native_acceptance();
        done.store(true, Ordering::SeqCst);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    println!("native acceptance: unsupported platform; not executed");
}

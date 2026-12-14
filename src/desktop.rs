//! Desktop resident application. All monitor I/O runs on a bounded worker queue.
#[cfg(any(windows, target_os = "macos", test))]
use crate::config::Binding;
#[cfg(any(windows, target_os = "macos", test))]
use crate::ddc::controller::{resolve_display, set_input_verified, DisplayController};
#[cfg(any(windows, target_os = "macos", test))]
use crate::ddc::vcp;

#[cfg(any(windows, target_os = "macos", test))]
pub fn apply_binding(ctrl: &dyn DisplayController, binding: &Binding) -> Result<String, String> {
    let displays = ctrl.enumerate().map_err(|e| e.to_string())?;
    let display = resolve_display(&displays, &binding.display)
        .ok_or_else(|| format!("display not found: {}", binding.display))?;
    let value = if let Some(input) = &binding.input {
        vcp::parse_input(input).ok_or("invalid input")?
    } else if let Some([a, b]) = &binding.toggle {
        let a = vcp::parse_input(a).ok_or("invalid toggle input")?;
        let b = vcp::parse_input(b).ok_or("invalid toggle input")?;
        if ctrl.get_input(&display.id).map_err(|e| e.to_string())? == a {
            b
        } else {
            a
        }
    } else {
        return Err("action has no input or toggle".into());
    };
    set_input_verified(ctrl, &display.id, value).map_err(|e| e.to_string())?;
    Ok(format!("{} → {}", display.name, vcp::describe_input(value)))
}

#[cfg(any(windows, target_os = "macos"))]
#[path = "desktop/native.rs"]
mod native;
#[cfg(any(windows, target_os = "macos"))]
pub use native::{autostart, run};

#[cfg(all(test, any(windows, target_os = "macos")))]
#[allow(dead_code)] // Invoked by the separate main-thread acceptance harness.
pub(crate) fn native_acceptance() {
    native::acceptance();
}

pub fn validate_shortcuts(config: &crate::config::Config) -> Result<(), String> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        use std::str::FromStr;
        let mut ids = std::collections::HashSet::new();
        for binding in &config.hotkeys {
            let key = global_hotkey::hotkey::HotKey::from_str(&binding.shortcut)
                .map_err(|e| format!("invalid hotkey {}: {e}", binding.shortcut))?;
            if !ids.insert(key.id()) {
                return Err(format!("duplicate hotkey: {}", binding.shortcut));
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = config;
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn run() -> Result<(), String> {
    Err("tray UI is supported on Windows and macOS".into())
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn autostart(_: &str) -> Result<(), String> {
    Err("autostart is supported on Windows and macOS".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ddc::{
        capabilities::Capabilities,
        controller::{Display, DisplayId},
        error::DdcError,
    };
    use std::sync::Mutex;
    struct Mock {
        current: u8,
        fail: bool,
        written: Mutex<Vec<u8>>,
    }
    impl DisplayController for Mock {
        fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
            Ok(vec![Display {
                id: DisplayId("TEST-1234-5678".into()),
                name: "Test monitor".into(),
                index: 1,
            }])
        }
        fn capabilities(&self, _: &DisplayId) -> Result<Capabilities, DdcError> {
            Ok(Capabilities::default())
        }
        fn get_input(&self, _: &DisplayId) -> Result<u8, DdcError> {
            if self.fail {
                Err(DdcError::Timeout)
            } else {
                Ok(self
                    .written
                    .lock()
                    .unwrap()
                    .last()
                    .copied()
                    .unwrap_or(self.current))
            }
        }
        fn set_input(&self, _: &DisplayId, value: u8) -> Result<(), DdcError> {
            if self.fail {
                Err(DdcError::NotSupported)
            } else {
                self.written.lock().unwrap().push(value);
                Ok(())
            }
        }
    }
    fn binding() -> Binding {
        Binding {
            display: "TEST-1234-5678".into(),
            shortcut: "Ctrl+Alt+KeyM".into(),
            input: None,
            toggle: Some(["hdmi1".into(), "dp1".into()]),
        }
    }
    #[test]
    fn toggle_uses_current_input_and_stable_id() {
        for (current, target) in [(0x11, 0x0f), (0x0f, 0x11), (0x12, 0x11)] {
            let mock = Mock {
                current,
                fail: false,
                written: Mutex::new(Vec::new()),
            };
            assert!(apply_binding(&mock, &binding()).is_ok());
            assert_eq!(*mock.written.lock().unwrap(), [target]);
        }
    }
    #[test]
    fn failure_and_missing_display_never_write() {
        let mock = Mock {
            current: 0x11,
            fail: true,
            written: Mutex::new(Vec::new()),
        };
        assert!(apply_binding(&mock, &binding())
            .unwrap_err()
            .contains("time"));
        let mut action = binding();
        action.display = "MISSING".into();
        assert!(apply_binding(&mock, &action)
            .unwrap_err()
            .contains("not found"));
        action.display = "TEST-1234-5678".into();
        action.toggle = None;
        action.input = Some("hdmi1".into());
        assert!(apply_binding(&mock, &action).is_err());
        assert!(mock.written.lock().unwrap().is_empty());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn validates_native_shortcuts_without_registering_them() {
        let mut config = crate::config::Config {
            hotkeys: vec![binding()],
            ..Default::default()
        };
        assert!(validate_shortcuts(&config).is_ok());
        config.hotkeys[0].shortcut = "Control+DefinitelyNotAKey".into();
        assert!(validate_shortcuts(&config)
            .unwrap_err()
            .contains("invalid hotkey"));
        config.hotkeys[0].shortcut = "Ctrl+Alt+KeyM".into();
        let mut duplicate = binding();
        duplicate.shortcut = "Control+Alt+KeyM".into();
        config.hotkeys.push(duplicate);
        assert!(validate_shortcuts(&config)
            .unwrap_err()
            .contains("duplicate hotkey"));
    }
}

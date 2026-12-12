//! Startup registration is strictly per-user; never touch HKLM or override
//! the user's Windows Startup Apps decision.

use windows_registry::{Key, CURRENT_USER};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Shift Monitor";
const NOT_FOUND: i32 = 0x8007_0002u32 as i32;

fn optional<T>(result: windows_registry::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code().0 == NOT_FOUND => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn command(exe: &str) -> Result<String, String> {
    if exe.is_empty() || exe.contains(['\0', '"']) {
        return Err("invalid executable path for autostart".into());
    }
    Ok(format!("\"{exe}\" --tray"))
}

fn approved() -> Result<bool, String> {
    let Some(key) = optional(CURRENT_USER.open(APPROVED))? else {
        return Ok(true);
    };
    let Some(value) = optional(key.get_value(NAME))? else {
        return Ok(true);
    };
    approval(&value)
}

fn approval(bytes: &[u8]) -> Result<bool, String> {
    match bytes.first() {
        Some(2 | 6) if bytes.len() >= 12 => Ok(true),
        Some(3 | 7) if bytes.len() >= 12 => Ok(false),
        _ => Err("cannot interpret Windows Startup Apps state for Shift Monitor".into()),
    }
}

fn registered() -> Result<bool, String> {
    let Some(key) = optional(CURRENT_USER.open(RUN))? else {
        return Ok(false);
    };
    Ok(optional(key.get_string(NAME))?.is_some())
}

fn remove_registration() -> Result<(), String> {
    let key = optional(CURRENT_USER.options().write().open(RUN))?;
    if let Some(key) = key {
        optional(key.remove_value(NAME))?;
    }
    Ok(())
}

pub fn autostart(action: &str) -> Result<(), String> {
    match action {
        "enable" => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command = command(exe.to_str().ok_or("executable path is not UTF-8")?)?;
            let allowed = approved()?;
            let key: Key = CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
            key.set_string(NAME, command).map_err(|e| e.to_string())?;
            if !allowed {
                eprintln!("registered for this user, but Windows Startup Apps has disabled Shift Monitor; enable it there to launch at sign-in");
            }
            Ok(())
        }
        "disable" => remove_registration(),
        "status" => {
            println!(
                "{}",
                if registered()? && approved()? {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            Ok(())
        }
        _ => Err("--autostart expects enable, disable or status".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_preserves_spaces_and_unicode() {
        assert_eq!(
            command(r"C:\Program Files\显示器\shift-monitor.exe").unwrap(),
            "\"C:\\Program Files\\显示器\\shift-monitor.exe\" --tray"
        );
        assert!(command("bad\"path").is_err());
        assert!(command("bad\0path").is_err());
    }

    #[test]
    fn windows_startup_app_overrides_are_respected() {
        for state in [2, 6] {
            let mut bytes = [0; 12];
            bytes[0] = state;
            assert_eq!(approval(&bytes), Ok(true));
        }
        for state in [3, 7] {
            let mut bytes = [0; 12];
            bytes[0] = state;
            assert_eq!(approval(&bytes), Ok(false));
        }
        assert!(approval(&[]).is_err());
        assert!(approval(&[2]).is_err());
    }
}

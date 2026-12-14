//! The platform-neutral controller interface (frozen for v1).

use super::capabilities::Capabilities;
use super::error::DdcError;

/// Stable display identifier derived from EDID, e.g. `DEL-A0B3-3F2C`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DisplayId(pub String);

#[derive(Debug, Clone)]
pub struct Display {
    pub id: DisplayId,
    pub name: String,
    /// 1-based position used by the CLI.
    pub index: usize,
}

pub trait DisplayController: Send {
    fn enumerate(&self) -> Result<Vec<Display>, DdcError>;
    fn capabilities(&self, id: &DisplayId) -> Result<Capabilities, DdcError>;
    fn get_input(&self, id: &DisplayId) -> Result<u8, DdcError>;
    fn set_input(&self, id: &DisplayId, value: u8) -> Result<(), DdcError>;
}

/// A successful write only acknowledges sending the request. Confirm the input
/// separately: displays can silently ignore it or return to the original input.
pub fn set_input_verified(
    controller: &dyn DisplayController,
    id: &DisplayId,
    value: u8,
) -> Result<(), DdcError> {
    set_input_with_wait(controller, id, value, std::thread::sleep)
}

fn set_input_with_wait(
    controller: &dyn DisplayController,
    id: &DisplayId,
    value: u8,
    mut wait: impl FnMut(std::time::Duration),
) -> Result<(), DdcError> {
    controller.set_input(id, value)?;
    let mut observed = None;
    let mut read_error = None;
    for delay in [250, 500, 1000, 1000] {
        wait(std::time::Duration::from_millis(delay));
        match controller.get_input(id) {
            Ok(current) if current == value => return Ok(()),
            Ok(current) => {
                observed = Some(current);
                read_error = None;
            }
            Err(error) => read_error = Some(error),
        }
    }
    let state = observed
        .map(|current| format!("last reported input is 0x{current:02X}"))
        .unwrap_or_else(|| "the display could not be read after the request".into());
    let detail = read_error
        .map(|error| format!("; readback: {error}"))
        .unwrap_or_default();
    Err(DdcError::Platform(format!(
        "input request 0x{value:02X} was sent but the change is unconfirmed: {state}{detail}. \
         Check the target cable/device and the monitor's Input Select/Auto Detect settings. \
         If the control link disappeared, the input may have changed; check the monitor OSD. \
         / 切源请求已发送，但未确认成功，请检查目标端口信号及显示器菜单"
    )))
}

/// Finds a display by 1-based index or by id (case-insensitive).
pub fn resolve_display<'a>(displays: &'a [Display], selector: &str) -> Option<&'a Display> {
    let sel = selector.trim();
    if let Ok(n) = sel.parse::<usize>() {
        if let Some(d) = displays.iter().find(|d| d.index == n) {
            return Some(d);
        }
    }
    displays.iter().find(|d| d.id.0.eq_ignore_ascii_case(sel))
}

/// Returns `base`, or `base#2`, `base#3`, ... when `base` is already taken.
pub fn unique_id(taken: &[String], base: String) -> String {
    if !taken.contains(&base) {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}#{n}");
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SwitchingMock {
        replies: std::sync::Mutex<std::collections::VecDeque<Result<u8, DdcError>>>,
        write_error: Option<DdcError>,
        writes: std::sync::Mutex<Vec<u8>>,
    }

    impl DisplayController for SwitchingMock {
        fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
            unreachable!()
        }
        fn capabilities(&self, _: &DisplayId) -> Result<Capabilities, DdcError> {
            unreachable!()
        }
        fn get_input(&self, _: &DisplayId) -> Result<u8, DdcError> {
            self.replies
                .lock()
                .unwrap()
                .pop_front()
                .expect("bounded readback")
        }
        fn set_input(&self, _: &DisplayId, value: u8) -> Result<(), DdcError> {
            self.writes.lock().unwrap().push(value);
            self.write_error.clone().map_or(Ok(()), Err)
        }
    }

    #[test]
    fn input_write_waits_for_confirmation_without_rewriting() {
        let mock = SwitchingMock {
            replies: std::sync::Mutex::new([Ok(0x11), Ok(0x0f)].into()),
            write_error: None,
            writes: std::sync::Mutex::new(vec![]),
        };
        let mut waits = vec![];
        assert!(
            set_input_with_wait(&mock, &DisplayId("test".into()), 0x0f, |d| waits.push(d)).is_ok()
        );
        assert_eq!(*mock.writes.lock().unwrap(), [0x0f]);
        assert_eq!(waits.len(), 2);
    }

    #[test]
    fn ignored_input_write_is_not_reported_as_success() {
        let mock = SwitchingMock {
            replies: std::sync::Mutex::new([Ok(0x11), Ok(0x11), Ok(0x11), Ok(0x11)].into()),
            write_error: None,
            writes: std::sync::Mutex::new(vec![]),
        };
        let error =
            set_input_with_wait(&mock, &DisplayId("test".into()), 0x0f, |_| {}).unwrap_err();
        assert!(error.to_string().contains("unconfirmed"));
        assert!(error.to_string().contains("0x11"));
        assert_eq!(error.exit_code(), 1);
        assert_eq!(*mock.writes.lock().unwrap(), [0x0f]);
    }

    #[test]
    fn losing_control_link_is_reported_as_uncertain() {
        let mock = SwitchingMock {
            replies: std::sync::Mutex::new(vec![Err(DdcError::NoDevice); 4].into()),
            write_error: None,
            writes: std::sync::Mutex::new(vec![]),
        };
        let error =
            set_input_with_wait(&mock, &DisplayId("test".into()), 0x0f, |_| {}).unwrap_err();
        assert!(error.to_string().contains("may have changed"));
        assert_eq!(*mock.writes.lock().unwrap(), [0x0f]);
    }

    #[test]
    fn rejected_write_preserves_error_and_never_reads_back() {
        let mock = SwitchingMock {
            replies: std::sync::Mutex::new(Default::default()),
            write_error: Some(DdcError::Timeout),
            writes: std::sync::Mutex::new(vec![]),
        };
        assert_eq!(
            set_input_with_wait(&mock, &DisplayId("test".into()), 0x0f, |_| {}),
            Err(DdcError::Timeout)
        );
    }

    fn display(index: usize, id: &str) -> Display {
        Display {
            id: DisplayId(id.to_string()),
            name: format!("Monitor {index}"),
            index,
        }
    }

    #[test]
    fn resolves_by_index_and_id() {
        let ds = vec![display(1, "DEL-A0B3-3F2C"), display(2, "LGD-0001-ABCD")];
        assert_eq!(resolve_display(&ds, "2").unwrap().index, 2);
        assert_eq!(resolve_display(&ds, "del-a0b3-3f2c").unwrap().index, 1);
        assert!(resolve_display(&ds, "3").is_none());
        assert!(resolve_display(&ds, "nope").is_none());
    }

    #[test]
    fn makes_ids_unique() {
        let mut taken = Vec::new();
        for _ in 0..3 {
            let id = unique_id(&taken, "DEL-A0B3-3F2C".to_string());
            taken.push(id);
        }
        assert_eq!(
            taken,
            vec!["DEL-A0B3-3F2C", "DEL-A0B3-3F2C#2", "DEL-A0B3-3F2C#3"]
        );
    }
}

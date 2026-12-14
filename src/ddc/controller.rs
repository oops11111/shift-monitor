//! The platform-neutral controller interface.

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
    fn get_input(&self, id: &DisplayId) -> Result<u16, DdcError>;
    fn set_input(
        &self,
        id: &DisplayId,
        value: u16,
        verify: bool,
    ) -> Result<SwitchOutcome, DdcError>;
}

/// A write error is returned separately from any outcome after acknowledgement.
#[derive(Debug, PartialEq, Eq)]
pub enum SwitchOutcome {
    Confirmed,
    Sent,
    Unconfirmed {
        last: Option<u16>,
        error: Option<DdcError>,
    },
}

impl SwitchOutcome {
    pub fn message(&self, target: u16) -> String {
        match self {
            Self::Confirmed => super::vcp::describe_input(target),
            Self::Sent => format!("Input 0x{target:04X} sent without verification"),
            Self::Unconfirmed { last, error } => {
                let mut msg = format!("Input 0x{target:04X} sent but unconfirmed / 已发送，未确认");
                if let Some(last) = last {
                    msg.push_str(&format!(". Last input: 0x{last:04X}"));
                }
                if let Some(error) = error {
                    msg.push_str(&format!(". Readback: {error}. The input may have changed if the control link disappeared."));
                }
                msg
            }
        }
    }
}

/// One open physical display. Verification must not re-enumerate or call a retrying read.
pub trait InputChannel {
    fn read_once(&mut self) -> Result<u16, DdcError>;
    fn write_once(&mut self, value: u16) -> Result<(), DdcError>;

    fn change(&mut self, value: u16, verify: bool) -> Result<SwitchOutcome, DdcError> {
        change_with_wait(self, value, verify, std::thread::sleep)
    }
}

fn change_with_wait(
    channel: &mut (impl InputChannel + ?Sized),
    value: u16,
    verify: bool,
    mut wait: impl FnMut(std::time::Duration),
) -> Result<SwitchOutcome, DdcError> {
    channel.write_once(value)?;
    if !verify {
        return Ok(SwitchOutcome::Sent);
    }
    let mut last = None;
    let mut error = None;
    for delay in [250, 500, 1000, 1000] {
        wait(std::time::Duration::from_millis(delay));
        match channel.read_once() {
            Ok(current) if current == value => return Ok(SwitchOutcome::Confirmed),
            Ok(current) => {
                last = Some(current);
                error = None;
            }
            Err(e) => {
                let transient = e.transient();
                error = Some(e);
                if !transient {
                    break;
                }
            }
        }
    }
    Ok(SwitchOutcome::Unconfirmed { last, error })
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

    #[derive(Default)]
    struct SwitchingMock {
        replies: std::collections::VecDeque<Result<u16, DdcError>>,
        write_error: Option<DdcError>,
        writes: Vec<u16>,
    }

    impl InputChannel for SwitchingMock {
        fn read_once(&mut self) -> Result<u16, DdcError> {
            self.replies.pop_front().expect("unexpected read")
        }
        fn write_once(&mut self, value: u16) -> Result<(), DdcError> {
            self.writes.push(value);
            self.write_error.clone().map_or(Ok(()), Err)
        }
    }

    #[test]
    fn confirmation_compares_both_bytes_without_rewriting() {
        let mut mock = SwitchingMock {
            replies: [Ok(15), Err(DdcError::Checksum), Ok(0x010F)].into(),
            ..Default::default()
        };
        let mut waits = vec![];
        assert_eq!(
            change_with_wait(&mut mock, 0x010F, true, |d| waits.push(d.as_millis())),
            Ok(SwitchOutcome::Confirmed)
        );
        assert_eq!(mock.writes, [0x010F]);
        assert_eq!(waits, [250, 500, 1000]);
    }

    #[test]
    fn verification_has_a_single_read_budget() {
        for reply in [Err(DdcError::Timeout), Ok(0x11)] {
            let mut mock = SwitchingMock {
                replies: vec![reply.clone(); 4].into(),
                ..Default::default()
            };
            let outcome = change_with_wait(&mut mock, 15, true, |_| {}).unwrap();
            assert_eq!(
                outcome,
                SwitchOutcome::Unconfirmed {
                    last: reply.clone().ok(),
                    error: reply.err()
                }
            );
            assert!(mock.replies.is_empty());
            assert_eq!(mock.writes, [15]);
        }
    }

    #[test]
    fn lost_link_stops_verification_and_preserves_observation() {
        let mut mock = SwitchingMock {
            replies: [Ok(0x0111), Err(DdcError::NoDevice)].into(),
            ..Default::default()
        };
        let result = change_with_wait(&mut mock, 15, true, |_| {}).unwrap();
        assert_eq!(
            result,
            SwitchOutcome::Unconfirmed {
                last: Some(0x0111),
                error: Some(DdcError::NoDevice)
            }
        );
        assert!(result.message(15).contains("may have changed"));
        assert!(result.message(15).contains("0x0111"));
    }

    #[test]
    fn rejected_writes_and_no_verify_never_poll() {
        let mut mock = SwitchingMock::default();
        assert_eq!(
            change_with_wait(&mut mock, 0x0F00, false, |_| panic!()),
            Ok(SwitchOutcome::Sent)
        );
        mock.write_error = Some(DdcError::Timeout);
        for verify in [true, false] {
            assert_eq!(
                change_with_wait(&mut mock, 15, verify, |_| panic!()),
                Err(DdcError::Timeout)
            );
        }
        assert_eq!(mock.writes, [0x0F00, 15, 15]);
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

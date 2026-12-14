//! Platform-independent DDC/CI logic: types, VCP tables and parsers.

pub mod capabilities;
pub mod controller;
pub mod edid;
pub mod error;
pub mod vcp;

use error::DdcError;
use std::thread;
use std::time::Duration;

/// Runs `f`, retrying up to three more times (50 / 100 / 100 ms apart) on transient read errors.
pub fn retry<T>(mut f: impl FnMut() -> Result<T, DdcError>) -> Result<T, DdcError> {
    const DELAYS_MS: [u64; 3] = [50, 100, 100];
    let mut attempt = 0;
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => {
                if !e.transient() || attempt >= DELAYS_MS.len() {
                    return Err(e);
                }
                thread::sleep(Duration::from_millis(DELAYS_MS[attempt]));
                attempt += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_transient_reads_are_retried() {
        for error in [
            DdcError::NoDevice,
            DdcError::NotSupported,
            DdcError::Platform("unknown".into()),
            DdcError::Timeout,
            DdcError::Checksum,
        ] {
            let mut count = 0;
            let result: Result<(), _> = retry(|| {
                count += 1;
                Err(error.clone())
            });
            assert_eq!(
                count,
                if matches!(error, DdcError::Timeout | DdcError::Checksum) {
                    4
                } else {
                    1
                }
            );
            assert_eq!(result, Err(error));
        }
    }
}

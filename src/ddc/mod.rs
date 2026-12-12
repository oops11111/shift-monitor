//! Platform-independent DDC/CI logic: types, VCP tables and parsers.

pub mod capabilities;
pub mod controller;
pub mod edid;
pub mod error;
pub mod vcp;

use error::DdcError;
use std::thread;
use std::time::Duration;

/// Runs `f`, retrying up to three more times (50 / 100 / 100 ms apart) on failure.
pub fn retry<T>(mut f: impl FnMut() -> Result<T, DdcError>) -> Result<T, DdcError> {
    const DELAYS_MS: [u64; 3] = [50, 100, 100];
    let mut attempt = 0;
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => {
                if attempt >= DELAYS_MS.len() {
                    return Err(e);
                }
                thread::sleep(Duration::from_millis(DELAYS_MS[attempt]));
                attempt += 1;
            }
        }
    }
}

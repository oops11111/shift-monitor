//! Placeholder backend for platforms that are not implemented yet (macOS: M3).

use crate::ddc::capabilities::Capabilities;
use crate::ddc::controller::{Display, DisplayController, DisplayId};
use crate::ddc::error::DdcError;

pub struct UnsupportedController;

fn not_implemented<T>() -> Result<T, DdcError> {
    Err(DdcError::Platform(
        "this platform is not implemented yet (Windows only for now)".to_string(),
    ))
}

impl DisplayController for UnsupportedController {
    fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
        not_implemented()
    }

    fn capabilities(&self, _id: &DisplayId) -> Result<Capabilities, DdcError> {
        not_implemented()
    }

    fn get_input(&self, _id: &DisplayId) -> Result<u8, DdcError> {
        not_implemented()
    }

    fn set_input(&self, _id: &DisplayId, _value: u8) -> Result<(), DdcError> {
        not_implemented()
    }
}

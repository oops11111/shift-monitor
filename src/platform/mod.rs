//! Platform backends. Only this module tree may contain `cfg(target_os)` code
//! and `unsafe` FFI.

use crate::ddc::controller::DisplayController;

#[cfg(not(windows))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub fn make_controller() -> Box<dyn DisplayController> {
    Box::new(windows::WindowsController)
}

#[cfg(not(windows))]
pub fn make_controller() -> Box<dyn DisplayController> {
    Box::new(unsupported::UnsupportedController)
}

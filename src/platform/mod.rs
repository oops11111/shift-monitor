//! Display-control platform backends. Native integrations and unsafe FFI stay
//! behind platform boundaries; desktop UI modules also select native targets.

use crate::ddc::controller::DisplayController;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(windows, target_os = "macos")))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub fn make_controller() -> Box<dyn DisplayController> {
    Box::new(windows::WindowsController)
}

#[cfg(target_os = "macos")]
pub fn make_controller() -> Box<dyn DisplayController> {
    Box::new(macos::MacosController)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn make_controller() -> Box<dyn DisplayController> {
    Box::new(unsupported::UnsupportedController)
}

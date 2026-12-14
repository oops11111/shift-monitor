//! macOS transport backed by ddc-macos: Intel IOKit I2C and Apple Silicon IOAVService.
//!
//! IOAVService/CoreDisplay are private Apple interfaces. Availability depends on
//! macOS, the display and the connection; DisplayLink and some docks cannot carry
//! DDC/CI. The dependency enumerates active displays with an accessible DDC service
//! (mirrored secondary displays may not appear). Handles are local to each call.

use ddc::{commands::CapabilitiesRequest, Ddc, DdcCommand, DdcHost, ErrorCode};
use ddc_macos::{Error, Monitor};

use crate::ddc::capabilities::Capabilities;
use crate::ddc::controller::{
    unique_id, Display, DisplayController, DisplayId, InputChannel, SwitchOutcome,
};
use crate::ddc::edid::{fold_hash, Edid};
use crate::ddc::error::DdcError;
use crate::ddc::retry;
use crate::ddc::vcp::VCP_INPUT_SOURCE;

pub struct MacosController;

struct Item {
    display: Display,
    monitor: Monitor,
}

fn translate(error: Error) -> DdcError {
    match error {
        Error::ServiceNotFound | Error::DisplayLocationNotFound => DdcError::NotSupported,
        Error::Ddc(ErrorCode::InvalidChecksum) => DdcError::Checksum,
        Error::Ddc(ErrorCode::Invalid(message)) if message == "Unsupported VCP code" => {
            DdcError::NotSupported
        }
        // kIOReturnTimeout / kIOReturnUnsupported / kIOReturnNoDevice.
        Error::Io(code) if code as u32 == 0xe000_02d6 => DdcError::Timeout,
        Error::Io(code) if code as u32 == 0xe000_02c0 => DdcError::NoDevice,
        Error::Io(code) if code as u32 == 0xe000_02c7 => DdcError::NotSupported,
        other => DdcError::Platform(format!("macOS DDC/CI: {other}")),
    }
}

fn collect() -> Result<Vec<Item>, DdcError> {
    let mut items: Vec<Item> = Vec::new();
    for monitor in Monitor::enumerate().map_err(translate)? {
        if monitor.handle().is_builtin() {
            continue;
        }
        let edid = monitor.edid().and_then(|data| Edid::parse(&data));
        let base = edid.as_ref().map(Edid::stable_id).unwrap_or_else(|| {
            let display = monitor.handle();
            let serial = monitor.serial_number().unwrap_or_default();
            let identity = format!(
                "{}:{}:{serial}",
                display.vendor_number(),
                display.model_number()
            );
            format!(
                "MAC-{:04X}-{:04X}",
                display.model_number(),
                fold_hash(identity.as_bytes())
            )
        });
        let taken: Vec<String> = items.iter().map(|item| item.display.id.0.clone()).collect();
        let name = edid
            .and_then(|edid| edid.name)
            .unwrap_or_else(|| monitor.description());
        items.push(Item {
            display: Display {
                id: DisplayId(unique_id(&taken, base)),
                name,
                index: items.len() + 1,
            },
            monitor,
        });
    }
    Ok(items)
}

fn with_monitor<T>(
    id: &DisplayId,
    operation: impl FnOnce(&mut Monitor) -> Result<T, DdcError>,
) -> Result<T, DdcError> {
    let mut item = collect()?
        .into_iter()
        .find(|item| &item.display.id == id)
        .ok_or(DdcError::NoDevice)?;
    let result = operation(&mut item.monitor);
    // Handles are reacquired for the next operation, so carry the final protocol
    // delay out before dropping this handle and losing its Delay state.
    item.monitor.sleep();
    result
}

impl DisplayController for MacosController {
    fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
        Ok(collect()?.into_iter().map(|item| item.display).collect())
    }

    fn capabilities(&self, id: &DisplayId) -> Result<Capabilities, DdcError> {
        with_monitor(id, |monitor| {
            // Use bounded capability requests instead of the dependency's
            // unbounded capabilities_string loop: malformed displays must not
            // wrap the 16-bit offset or keep the tray worker busy indefinitely.
            let mut bytes = Vec::new();
            const MAX_CAPABILITIES: usize = 8192;
            loop {
                let offset = bytes.len() as u16;
                let reply = retry(|| {
                    monitor.sleep();
                    monitor
                        .execute(CapabilitiesRequest::new(offset))
                        .map_err(translate)
                })?;
                if reply.offset != offset {
                    return Err(DdcError::Platform(
                        "macOS DDC/CI: invalid capabilities offset".into(),
                    ));
                }
                if reply.data.is_empty() {
                    break;
                }
                if bytes.len() + reply.data.len() > MAX_CAPABILITIES {
                    return Err(DdcError::Platform(
                        "macOS DDC/CI: capabilities exceed 8192 bytes".into(),
                    ));
                }
                bytes.extend_from_slice(&reply.data);
                if bytes.contains(&0) {
                    break;
                }
            }
            Capabilities::parse(&String::from_utf8_lossy(&bytes))
                .map_err(|_| DdcError::NotSupported)
        })
    }

    fn get_input(&self, id: &DisplayId) -> Result<u16, DdcError> {
        with_monitor(id, |monitor| retry(|| monitor.read_once()))
    }

    fn set_input(
        &self,
        id: &DisplayId,
        value: u16,
        verify: bool,
    ) -> Result<SwitchOutcome, DdcError> {
        with_monitor(id, |monitor| monitor.change(value, verify))
    }
}

impl InputChannel for Monitor {
    fn read_once(&mut self) -> Result<u16, DdcError> {
        self.sleep();
        self.get_vcp_feature(VCP_INPUT_SOURCE)
            .map(|value| value.value())
            .map_err(translate)
    }
    fn write_once(&mut self, value: u16) -> Result<(), DdcError> {
        self.sleep();
        self.set_vcp_feature(VCP_INPUT_SOURCE, value)
            .map_err(translate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_checksum_and_timeout_errors() {
        assert_eq!(
            translate(Error::Io(0xe000_02c0u32 as i32)),
            DdcError::NoDevice
        );
        assert_eq!(
            translate(Error::Ddc(ErrorCode::InvalidChecksum)),
            DdcError::Checksum
        );
        assert_eq!(
            translate(Error::Io(0xe000_02d6u32 as i32)),
            DdcError::Timeout
        );
        assert_eq!(translate(Error::ServiceNotFound), DdcError::NotSupported);
        assert_eq!(
            translate(Error::Io(0xe000_02c7u32 as i32)),
            DdcError::NotSupported
        );
    }

    #[test]
    fn maps_monitor_unsupported_status_without_hiding_other_protocol_errors() {
        assert_eq!(
            translate(Error::Ddc(ErrorCode::Invalid(
                "Unsupported VCP code".into()
            ))),
            DdcError::NotSupported
        );
        assert!(matches!(
            translate(Error::Ddc(ErrorCode::Invalid(
                "other protocol error".into()
            ))),
            DdcError::Platform(_)
        ));
    }
}

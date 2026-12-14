//! Windows DDC/CI backend built on dxva2 (Monitor Configuration API).
//!
//! The Win32 functions are declared by hand so the crate has no dependencies.
//! Every call that needs a physical-monitor handle re-enumerates the monitors
//! and releases the handles again when done (handles are short-lived).

use std::ffi::c_void;
use std::mem;
use std::ptr::{null, null_mut};

use crate::ddc::capabilities::Capabilities;
use crate::ddc::controller::{
    unique_id, Display, DisplayController, DisplayId, InputChannel, SwitchOutcome,
};
use crate::ddc::edid::{fold_hash, Edid};
use crate::ddc::error::DdcError;
use crate::ddc::retry;
use crate::ddc::vcp::VCP_INPUT_SOURCE;

// ---------------------------------------------------------------- FFI types

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `PHYSICAL_MONITOR` is declared with `#pragma pack(1)` in the SDK.
#[repr(C, packed(1))]
#[derive(Clone, Copy)]
struct PhysicalMonitor {
    handle: isize,
    description: [u16; 128],
}

#[repr(C)]
struct MonitorInfoExW {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
    device: [u16; 32],
}

#[repr(C)]
struct DisplayDeviceW {
    cb: u32,
    device_name: [u16; 32],
    device_string: [u16; 128],
    state_flags: u32,
    device_id: [u16; 128],
    device_key: [u16; 128],
}

type MonitorEnumProc = unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32;

#[link(name = "user32")]
extern "system" {
    fn EnumDisplayMonitors(
        hdc: isize,
        clip: *const Rect,
        callback: MonitorEnumProc,
        data: isize,
    ) -> i32;
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfoExW) -> i32;
    fn EnumDisplayDevicesW(
        device: *const u16,
        index: u32,
        display_device: *mut DisplayDeviceW,
        flags: u32,
    ) -> i32;
}

#[link(name = "dxva2")]
extern "system" {
    fn GetNumberOfPhysicalMonitorsFromHMONITOR(monitor: isize, count: *mut u32) -> i32;
    fn GetPhysicalMonitorsFromHMONITOR(
        monitor: isize,
        array_size: u32,
        array: *mut PhysicalMonitor,
    ) -> i32;
    fn DestroyPhysicalMonitors(array_size: u32, array: *mut PhysicalMonitor) -> i32;
    fn GetVCPFeatureAndVCPFeatureReply(
        monitor: isize,
        code: u8,
        code_type: *mut u32,
        current: *mut u32,
        maximum: *mut u32,
    ) -> i32;
    fn SetVCPFeature(monitor: isize, code: u8, value: u32) -> i32;
    fn GetCapabilitiesStringLength(monitor: isize, length: *mut u32) -> i32;
    fn CapabilitiesRequestAndCapabilitiesReply(monitor: isize, buffer: *mut u8, length: u32)
        -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        key: isize,
        sub_key: *const u16,
        options: u32,
        sam: u32,
        out: *mut isize,
    ) -> i32;
    fn RegCloseKey(key: isize) -> i32;
    fn RegEnumKeyExW(
        key: isize,
        index: u32,
        name: *mut u16,
        name_len: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_len: *mut u32,
        last_write: *mut c_void,
    ) -> i32;
    fn RegQueryValueExW(
        key: isize,
        name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_len: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLastError() -> u32;
}

const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
const KEY_READ: u32 = 0x0002_0019;

// ------------------------------------------------------------------ helpers

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_to_string(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

fn last_error() -> DdcError {
    let code = unsafe { GetLastError() };
    translate_error(code)
}

fn translate_error(code: u32) -> DdcError {
    match code {
        // Only explicit unsupported errors mean the feature is unavailable.
        0xC026_2580 | 0xC026_2584 => DdcError::NotSupported,
        0xC026_2581 | 0xC026_258C | 0xC026_258D | 0xC026_25D6 | 0xC026_25D7 => DdcError::NoDevice,
        0xC026_258B => DdcError::Checksum,
        0xC026_2589 => DdcError::Transport {
            code,
            description: "DDC/CI reply has an invalid command",
        },
        0xC026_258A => DdcError::Transport {
            code,
            description: "DDC/CI reply has an invalid length",
        },
        0xC026_2585 => {
            DdcError::Platform("DDC/CI reply contains invalid data (Win32 0xC0262585)".into())
        }
        0xC026_2582 => DdcError::Transport {
            code,
            description: "DDC/CI transmission failed",
        },
        0xC026_2583 => DdcError::Transport {
            code,
            description: "DDC/CI receive failed",
        },
        // ERROR_TIMEOUT
        1460 => DdcError::Timeout,
        _ => DdcError::Platform(format!("Win32 error 0x{code:08X}")),
    }
}

// ----------------------------------------------------------------- registry

fn reg_open(parent: isize, path: &str) -> Option<isize> {
    let wide = to_wide(path);
    let mut handle: isize = 0;
    let status = unsafe { RegOpenKeyExW(parent, wide.as_ptr(), 0, KEY_READ, &mut handle) };
    if status == 0 {
        Some(handle)
    } else {
        None
    }
}

fn reg_close(handle: isize) {
    unsafe {
        RegCloseKey(handle);
    }
}

fn reg_subkeys(handle: isize) -> Vec<String> {
    let mut names = Vec::new();
    let mut index = 0u32;
    loop {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                handle,
                index,
                buf.as_mut_ptr(),
                &mut len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status != 0 {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]));
        index += 1;
    }
    names
}

fn reg_value(handle: isize, name: &str) -> Option<Vec<u8>> {
    let wide = to_wide(name);
    let mut value_type: u32 = 0;
    let mut len: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            handle,
            wide.as_ptr(),
            null_mut(),
            &mut value_type,
            null_mut(),
            &mut len,
        )
    };
    if status != 0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    let status = unsafe {
        RegQueryValueExW(
            handle,
            wide.as_ptr(),
            null_mut(),
            &mut value_type,
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if status != 0 {
        return None;
    }
    buf.truncate(len as usize);
    Some(buf)
}

fn reg_string(handle: isize, name: &str) -> Option<String> {
    let bytes = reg_value(handle, name)?;
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(wide_to_string(&wide))
}

/// `device_id` looks like `MONITOR\DELA0B3\{4d36e96e-...}\0007`. The EDID lives
/// under `Enum\DISPLAY\<model>\<instance>\Device Parameters`, where the
/// instance is the one whose `Driver` value is `{guid}\0007`.
fn edid_bytes_from_registry(device_id: &str) -> Option<Vec<u8>> {
    let parts: Vec<&str> = device_id.split('\\').collect();
    if parts.len() < 4 || !parts[0].eq_ignore_ascii_case("MONITOR") {
        return None;
    }
    let driver = format!("{}\\{}", parts[2], parts[3]);
    let base = format!("SYSTEM\\CurrentControlSet\\Enum\\DISPLAY\\{}", parts[1]);
    let root = reg_open(HKEY_LOCAL_MACHINE, &base)?;
    let mut found = None;
    for sub in reg_subkeys(root) {
        let Some(key) = reg_open(root, &sub) else {
            continue;
        };
        let matches = reg_string(key, "Driver")
            .map(|d| d.eq_ignore_ascii_case(&driver))
            .unwrap_or(false);
        if matches {
            if let Some(params) = reg_open(key, "Device Parameters") {
                found = reg_value(params, "EDID");
                reg_close(params);
            }
        }
        reg_close(key);
        if found.is_some() {
            break;
        }
    }
    reg_close(root);
    found
}

// -------------------------------------------------------------- enumeration

unsafe extern "system" fn collect_monitor(
    monitor: isize,
    _hdc: isize,
    _rect: *mut Rect,
    data: isize,
) -> i32 {
    let list = &mut *(data as *mut Vec<isize>);
    list.push(monitor);
    1
}

/// NUL-terminated GDI device name (`\\.\DISPLAY1`) of a monitor handle.
fn adapter_device_name(monitor: isize) -> Option<Vec<u16>> {
    let mut info: MonitorInfoExW = unsafe { mem::zeroed() };
    info.size = mem::size_of::<MonitorInfoExW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let mut name = info.device.to_vec();
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    name.truncate(end);
    name.push(0);
    Some(name)
}

/// Only pair devices when active GDI and physical monitor counts agree.
/// An unmatched adapter falls back to physical descriptions instead of a guessed EDID.
fn active_ids(devices: impl Iterator<Item = (u32, String)>, count: usize) -> Vec<String> {
    const DISPLAY_DEVICE_ACTIVE: u32 = 1;
    let ids: Vec<_> = devices
        .filter(|(flags, _)| flags & DISPLAY_DEVICE_ACTIVE != 0)
        .map(|(_, id)| id)
        .collect();
    if ids.len() == count {
        ids
    } else {
        Vec::new()
    }
}

fn monitor_device_ids(adapter: &[u16], count: usize) -> Vec<String> {
    let devices = (0..).map_while(|index| {
        let mut dd: DisplayDeviceW = unsafe { mem::zeroed() };
        dd.cb = mem::size_of::<DisplayDeviceW>() as u32;
        if unsafe { EnumDisplayDevicesW(adapter.as_ptr(), index, &mut dd, 0) } == 0 {
            return None;
        }
        Some((dd.state_flags, wide_to_string(&dd.device_id)))
    });
    active_ids(devices, count)
}

fn fallback_id(device_id: Option<&str>, index: usize) -> String {
    let source = device_id
        .map(str::to_string)
        .unwrap_or_else(|| index.to_string());
    let hash = fold_hash(source.as_bytes());
    let model = device_id
        .and_then(|d| d.split('\\').nth(1))
        .filter(|m| m.len() >= 7 && m.is_ascii());
    match model {
        Some(m) => format!("{}-{}-{:04X}", &m[..3], m[3..7].to_ascii_uppercase(), hash),
        None => format!("UNK-0000-{hash:04X}"),
    }
}

struct Item {
    display: Display,
    handle: isize,
}

/// All physical monitors with live handles; handles are released on drop.
struct Monitors {
    groups: Vec<Vec<PhysicalMonitor>>,
    items: Vec<Item>,
}

impl Drop for Monitors {
    fn drop(&mut self) {
        for group in &mut self.groups {
            unsafe {
                DestroyPhysicalMonitors(group.len() as u32, group.as_mut_ptr());
            }
        }
    }
}

impl Monitors {
    fn collect() -> Result<Monitors, DdcError> {
        let mut hmonitors: Vec<isize> = Vec::new();
        let ok = unsafe {
            EnumDisplayMonitors(
                0,
                null(),
                collect_monitor,
                &mut hmonitors as *mut Vec<isize> as isize,
            )
        };
        if ok == 0 {
            return Err(DdcError::Platform("EnumDisplayMonitors failed".to_string()));
        }

        let mut mons = Monitors {
            groups: Vec::new(),
            items: Vec::new(),
        };
        let mut index = 0usize;
        for hmon in hmonitors {
            let mut count: u32 = 0;
            if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) } == 0
                || count == 0
            {
                continue;
            }
            let mut group = vec![
                PhysicalMonitor {
                    handle: 0,
                    description: [0u16; 128],
                };
                count as usize
            ];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, count, group.as_mut_ptr()) } == 0 {
                continue;
            }
            let ids = adapter_device_name(hmon)
                .map(|adapter| monitor_device_ids(&adapter, group.len()))
                .unwrap_or_default();

            for (j, pm) in group.iter().enumerate() {
                index += 1;
                let handle = pm.handle;
                let description_raw = pm.description;
                let description = wide_to_string(&description_raw);

                let device_id = ids.get(j).map(String::as_str);
                let edid = device_id
                    .and_then(edid_bytes_from_registry)
                    .and_then(|bytes| Edid::parse(&bytes));

                let name = edid
                    .as_ref()
                    .and_then(|e| e.name.clone())
                    .filter(|n| !n.is_empty())
                    .or_else(|| (!description.is_empty()).then(|| description.clone()))
                    .unwrap_or_else(|| "Unknown monitor".to_string());
                let base_id = match &edid {
                    Some(e) => e.stable_id(),
                    None => fallback_id(device_id, index),
                };
                let taken: Vec<String> =
                    mons.items.iter().map(|i| i.display.id.0.clone()).collect();

                mons.items.push(Item {
                    display: Display {
                        id: DisplayId(unique_id(&taken, base_id)),
                        name,
                        index,
                    },
                    handle,
                });
            }
            mons.groups.push(group);
        }
        Ok(mons)
    }

    fn handle_of(&self, id: &DisplayId) -> Result<isize, DdcError> {
        self.items
            .iter()
            .find(|i| &i.display.id == id)
            .map(|i| i.handle)
            .ok_or(DdcError::NoDevice)
    }
}

// --------------------------------------------------------------- controller

pub struct WindowsController;

impl DisplayController for WindowsController {
    fn enumerate(&self) -> Result<Vec<Display>, DdcError> {
        let mons = Monitors::collect()?;
        Ok(mons.items.iter().map(|i| i.display.clone()).collect())
    }

    fn capabilities(&self, id: &DisplayId) -> Result<Capabilities, DdcError> {
        let mons = Monitors::collect()?;
        let handle = mons.handle_of(id)?;
        let text = retry(|| {
            let mut len: u32 = 0;
            if unsafe { GetCapabilitiesStringLength(handle, &mut len) } == 0 || len == 0 {
                return Err(last_error());
            }
            let mut buf = vec![0u8; len as usize];
            if unsafe { CapabilitiesRequestAndCapabilitiesReply(handle, buf.as_mut_ptr(), len) }
                == 0
            {
                return Err(last_error());
            }
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            Ok(String::from_utf8_lossy(&buf[..end]).into_owned())
        })?;
        Capabilities::parse(&text).map_err(|_| DdcError::NotSupported)
    }

    fn get_input(&self, id: &DisplayId) -> Result<u16, DdcError> {
        let mons = Monitors::collect()?;
        let mut channel = WindowsInput(mons.handle_of(id)?);
        retry(|| channel.read_once())
    }

    fn set_input(
        &self,
        id: &DisplayId,
        value: u16,
        verify: bool,
    ) -> Result<SwitchOutcome, DdcError> {
        let mons = Monitors::collect()?;
        WindowsInput(mons.handle_of(id)?).change(value, verify)
    }
}

// The owning Monitors stays in scope through all verification reads.
struct WindowsInput(isize);

impl InputChannel for WindowsInput {
    fn read_once(&mut self) -> Result<u16, DdcError> {
        let mut current = 0;
        let ok = unsafe {
            GetVCPFeatureAndVCPFeatureReply(
                self.0,
                VCP_INPUT_SOURCE,
                null_mut(),
                &mut current,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        u16::try_from(current)
            .map_err(|_| DdcError::Platform(format!("Invalid VCP 0x60 reply: 0x{current:08X}")))
    }
    fn write_once(&mut self, value: u16) -> Result<(), DdcError> {
        if unsafe { SetVCPFeature(self.0, VCP_INPUT_SOURCE, u32::from(value)) } == 0 {
            Err(last_error())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;

    #[test]
    fn filters_stale_devices_before_pairing_physical_handles() {
        let rows = || {
            [(0, "stale"), (3, "first"), (2, "off"), (1, "second")]
                .into_iter()
                .map(|(flag, name)| (flag, name.to_string()))
        };
        assert_eq!(active_ids(rows(), 2), ["first", "second"]);
        assert!(active_ids(rows(), 1).is_empty());
        assert!(active_ids(rows(), 3).is_empty());
    }

    #[test]
    fn protocol_errors_are_not_misreported_as_unsupported() {
        for code in [0xC026_2582, 0xC026_2583, 0xC026_2589, 0xC026_258A] {
            let err = translate_error(code);
            assert!(err.transient());
            assert!(err.to_string().contains(&format!("0x{code:08X}")));
        }
        for code in [0xC026_2584, 0xC026_2585, 0xC026_258D, 0xC026_2501] {
            assert!(!translate_error(code).transient());
        }
        assert_eq!(translate_error(0xC026_258B), DdcError::Checksum);
        assert_eq!(translate_error(0xC026_258D), DdcError::NoDevice);
        assert_eq!(translate_error(0xC026_2584), DdcError::NotSupported);
        assert_eq!(translate_error(1460), DdcError::Timeout);
        assert!(matches!(
            translate_error(0xC026_2501),
            DdcError::Platform(_)
        ));
    }
}

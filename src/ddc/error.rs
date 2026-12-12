use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdcError {
    /// DDC/CI is disabled on the monitor, or the link does not pass it through.
    NotSupported,
    Timeout,
    // Windows APIs do not expose protocol-level checksum errors.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Checksum,
    NoDevice,
    Platform(String),
}

impl DdcError {
    /// Process exit code used by the CLI.
    pub fn exit_code(&self) -> i32 {
        match self {
            DdcError::NotSupported => 2,
            DdcError::NoDevice => 4,
            DdcError::Timeout => 5,
            DdcError::Checksum | DdcError::Platform(_) => 1,
        }
    }
}

impl fmt::Display for DdcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DdcError::NotSupported => write!(
                f,
                "cannot control this display; check that DDC/CI is enabled in the monitor's OSD menu \
                 and that the cable or dock passes DDC through / \
                 无法控制显示器，请检查显示器 OSD 菜单中是否已开启 DDC/CI"
            ),
            DdcError::Timeout => write!(f, "the display did not answer in time"),
            DdcError::Checksum => write!(f, "the display answered with a bad checksum"),
            DdcError::NoDevice => write!(f, "no such display"),
            DdcError::Platform(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DdcError {}

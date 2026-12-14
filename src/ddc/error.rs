use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DdcError {
    /// DDC/CI is disabled on the monitor, or the link does not pass it through.
    NotSupported,
    Timeout,
    Checksum,
    NoDevice,
    #[cfg(windows)]
    Transport {
        code: u32,
        description: &'static str,
    },
    Platform(String),
}

impl DdcError {
    pub fn transient(&self) -> bool {
        #[cfg(windows)]
        if matches!(self, Self::Transport { .. }) {
            return true;
        }
        matches!(self, Self::Timeout | Self::Checksum)
    }

    /// Process exit code used by the CLI.
    pub fn exit_code(&self) -> i32 {
        match self {
            DdcError::NotSupported => 2,
            DdcError::NoDevice => 4,
            DdcError::Timeout => 5,
            #[cfg(windows)]
            DdcError::Transport { .. } => 1,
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
            #[cfg(windows)]
            DdcError::Transport { code, description } => write!(f, "{description} (Win32 0x{code:08X})"),
            DdcError::Platform(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for DdcError {}

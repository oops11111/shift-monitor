//! VCP feature codes and the MCCS input-source value table.

pub const VCP_INPUT_SOURCE: u8 = 0x60;
#[allow(dead_code)] // Native APIs request capabilities without a VCP constant.
pub const VCP_CAPABILITIES: u8 = 0xF3;

const INPUTS: &[(u16, &str)] = &[
    (0x01, "VGA-1"),
    (0x02, "VGA-2"),
    (0x03, "DVI-1"),
    (0x04, "DVI-2"),
    (0x0F, "DisplayPort-1"),
    (0x10, "DisplayPort-2"),
    (0x11, "HDMI-1"),
    (0x12, "HDMI-2"),
    // Not in the MCCS standard; common on USB-C monitors but vendor dependent.
    (0x1B, "USB-C"),
];

pub fn input_name(value: u16) -> Option<&'static str> {
    INPUTS.iter().find(|(v, _)| *v == value).map(|(_, n)| *n)
}

/// Keep legacy two-digit output for byte values. Show both bytes otherwise.
pub fn format_value(value: u16) -> String {
    if value <= 0xFF {
        format!("0x{value:02X}")
    } else {
        format!("0x{value:04X}")
    }
}

pub fn describe_input(value: u16) -> String {
    match input_name(value) {
        Some(name) => format!("{name} ({})", format_value(value)),
        None => format!("Input {}", format_value(value)),
    }
}

/// Parses `0x11`, `17`, or a name such as `hdmi1`, `HDMI-1`, `dp2`, `usbc`.
pub fn parse_input(text: &str) -> Option<u16> {
    let t = text.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        if hex.len() > 4 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return u16::from_str_radix(hex, 16).ok();
    }
    if let Ok(n) = t.parse::<u16>() {
        return Some(n);
    }
    let norm: String = t
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | ' '))
        .flat_map(|c| c.to_lowercase())
        .collect();
    match norm.as_str() {
        "vga" | "vga1" => Some(0x01),
        "vga2" => Some(0x02),
        "dvi" | "dvi1" => Some(0x03),
        "dvi2" => Some(0x04),
        "dp" | "dp1" | "displayport" | "displayport1" => Some(0x0F),
        "dp2" | "displayport2" => Some(0x10),
        "hdmi" | "hdmi1" => Some(0x11),
        "hdmi2" => Some(0x12),
        "usbc" => Some(0x1B),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numbers_and_names() {
        assert_eq!(parse_input("0x11"), Some(0x11));
        assert_eq!(parse_input("0X0f"), Some(0x0F));
        assert_eq!(parse_input("17"), Some(17));
        assert_eq!(parse_input("HDMI-1"), Some(0x11));
        assert_eq!(parse_input("dp 2"), Some(0x10));
        assert_eq!(parse_input("USB_C"), Some(0x1B));
        assert_eq!(parse_input("nonsense"), None);
        for (s, v) in [
            ("0x000F", 15),
            ("0x010F", 271),
            ("0x0F00", 3840),
            ("65535", 65535),
        ] {
            assert_eq!(parse_input(s), Some(v));
            assert_eq!(parse_input(&format_value(v)), Some(v));
        }
        for s in ["0x10000", "65536", "0x", "0x+F"] {
            assert_eq!(parse_input(s), None);
        }
        assert_eq!(format_value(0x010F), "0x010F");
        assert_eq!(input_name(0x010F), None);
    }

    #[test]
    fn formats_values() {
        assert_eq!(format_value(0x0f), "0x0F");
        assert_eq!(describe_input(0x11), "HDMI-1 (0x11)");
        assert_eq!(describe_input(0x99), "Input 0x99");
    }
}

//! Minimal EDID base-block parser: manufacturer, product, serial and name.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edid {
    pub manufacturer: String,
    pub product_code: u16,
    pub serial: u32,
    /// Monitor name (descriptor 0xFC), e.g. "DELL U2723QE".
    pub name: Option<String>,
    /// Serial number string (descriptor 0xFF).
    pub serial_text: Option<String>,
}

const HEADER: [u8; 8] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];

fn letter(v: u16) -> char {
    if (1..=26).contains(&v) {
        (b'A' + (v as u8) - 1) as char
    } else {
        '?'
    }
}

fn descriptor_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&c| c == 0x0A).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

/// 32-bit FNV-1a folded to 16 bits.
pub fn fold_hash(data: &[u8]) -> u16 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in data {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    ((h >> 16) ^ (h & 0xFFFF)) as u16
}

impl Edid {
    pub fn parse(data: &[u8]) -> Option<Edid> {
        if data.len() < 128 || data[..8] != HEADER {
            return None;
        }
        let m = u16::from_be_bytes([data[8], data[9]]);
        let manufacturer: String = [(m >> 10) & 0x1F, (m >> 5) & 0x1F, m & 0x1F]
            .iter()
            .map(|&v| letter(v))
            .collect();
        let product_code = u16::from_le_bytes([data[10], data[11]]);
        let serial = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);

        let mut name = None;
        let mut serial_text = None;
        for off in [54usize, 72, 90, 108] {
            let d = &data[off..off + 18];
            if d[0] == 0 && d[1] == 0 && d[2] == 0 && d[4] == 0 {
                let text = descriptor_text(&d[5..18]);
                match d[3] {
                    0xFC => name = Some(text),
                    0xFF => serial_text = Some(text),
                    _ => {}
                }
            }
        }
        Some(Edid {
            manufacturer,
            product_code,
            serial,
            name,
            serial_text,
        })
    }

    /// `<MFG>-<PRODUCT hex>-<serial hash hex>`, e.g. `DEL-A0B3-3F2C`.
    pub fn stable_id(&self) -> String {
        let mut bytes = self.serial.to_le_bytes().to_vec();
        if let Some(s) = &self.serial_text {
            bytes.extend_from_slice(s.as_bytes());
        }
        format!(
            "{}-{:04X}-{:04X}",
            self.manufacturer,
            self.product_code,
            fold_hash(&bytes)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut e = vec![0u8; 128];
        e[..8].copy_from_slice(&HEADER);
        // "DEL": D=4, E=5, L=12 -> (4<<10)|(5<<5)|12 = 0x10AC
        e[8] = 0x10;
        e[9] = 0xAC;
        e[10] = 0xB3;
        e[11] = 0xA0;
        e[12..16].copy_from_slice(&[1, 2, 3, 4]);
        let mut desc = vec![0u8, 0, 0, 0xFC, 0];
        desc.extend_from_slice(b"DELL U2723QE\n");
        desc.resize(18, 0x20);
        e[54..72].copy_from_slice(&desc);
        e
    }

    #[test]
    fn parses_fields() {
        let edid = Edid::parse(&sample()).unwrap();
        assert_eq!(edid.manufacturer, "DEL");
        assert_eq!(edid.product_code, 0xA0B3);
        assert_eq!(edid.serial, 0x0403_0201);
        assert_eq!(edid.name.as_deref(), Some("DELL U2723QE"));
        assert!(edid.stable_id().starts_with("DEL-A0B3-"));
        assert_eq!(edid.stable_id().len(), "DEL-A0B3-0000".len());
    }

    #[test]
    fn rejects_bad_header_and_short_data() {
        assert!(Edid::parse(&[0u8; 128]).is_none());
        assert!(Edid::parse(&sample()[..64]).is_none());
    }

    #[test]
    fn stable_id_is_deterministic() {
        let a = Edid::parse(&sample()).unwrap().stable_id();
        let b = Edid::parse(&sample()).unwrap().stable_id();
        assert_eq!(a, b);
    }
}

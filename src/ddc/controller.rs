//! The platform-neutral controller interface (frozen for v1).

use super::capabilities::Capabilities;
use super::error::DdcError;

/// Stable display identifier derived from EDID, e.g. `DEL-A0B3-3F2C`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DisplayId(pub String);

#[derive(Debug, Clone)]
pub struct Display {
    pub id: DisplayId,
    pub name: String,
    /// 1-based position used by the CLI.
    pub index: usize,
}

pub trait DisplayController: Send {
    fn enumerate(&self) -> Result<Vec<Display>, DdcError>;
    fn capabilities(&self, id: &DisplayId) -> Result<Capabilities, DdcError>;
    fn get_input(&self, id: &DisplayId) -> Result<u8, DdcError>;
    fn set_input(&self, id: &DisplayId, value: u8) -> Result<(), DdcError>;
}

/// Finds a display by 1-based index or by id (case-insensitive).
pub fn resolve_display<'a>(displays: &'a [Display], selector: &str) -> Option<&'a Display> {
    let sel = selector.trim();
    if let Ok(n) = sel.parse::<usize>() {
        if let Some(d) = displays.iter().find(|d| d.index == n) {
            return Some(d);
        }
    }
    displays.iter().find(|d| d.id.0.eq_ignore_ascii_case(sel))
}

/// Returns `base`, or `base#2`, `base#3`, ... when `base` is already taken.
pub fn unique_id(taken: &[String], base: String) -> String {
    if !taken.contains(&base) {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}#{n}");
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(index: usize, id: &str) -> Display {
        Display {
            id: DisplayId(id.to_string()),
            name: format!("Monitor {index}"),
            index,
        }
    }

    #[test]
    fn resolves_by_index_and_id() {
        let ds = vec![display(1, "DEL-A0B3-3F2C"), display(2, "LGD-0001-ABCD")];
        assert_eq!(resolve_display(&ds, "2").unwrap().index, 2);
        assert_eq!(resolve_display(&ds, "del-a0b3-3f2c").unwrap().index, 1);
        assert!(resolve_display(&ds, "3").is_none());
        assert!(resolve_display(&ds, "nope").is_none());
    }

    #[test]
    fn makes_ids_unique() {
        let mut taken = Vec::new();
        for _ in 0..3 {
            let id = unique_id(&taken, "DEL-A0B3-3F2C".to_string());
            taken.push(id);
        }
        assert_eq!(
            taken,
            vec!["DEL-A0B3-3F2C", "DEL-A0B3-3F2C#2", "DEL-A0B3-3F2C#3"]
        );
    }
}

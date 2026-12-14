//! Parser for the MCCS capabilities string (VCP feature 0xF3).
//!
//! Example:
//! `(prot(monitor)type(LCD)model(XYZ)cmds(01 02)vcp(02 60(0F 11 12) D6(01 04))mccs_ver(2.1))`
//!
//! The parser is deliberately lenient: real monitors emit truncated strings,
//! stray whitespace and mixed case.

use std::collections::BTreeMap;

use super::vcp::VCP_INPUT_SOURCE;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Capabilities {
    pub raw: String,
    pub model: Option<String>,
    pub mccs_ver: Option<String>,
    /// VCP feature code -> allowed values (empty when the feature has none listed).
    pub vcp: BTreeMap<u8, Vec<u16>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Empty,
}

impl Capabilities {
    pub fn parse(input: &str) -> Result<Capabilities, ParseError> {
        let raw = input
            .trim_matches(|c: char| c == '\0' || c.is_whitespace())
            .to_string();
        if raw.is_empty() {
            return Err(ParseError::Empty);
        }
        let chars: Vec<char> = raw.chars().collect();
        let body: Vec<char> = if chars.first() == Some(&'(') {
            read_group(&chars, 1).0.chars().collect()
        } else {
            chars.clone()
        };

        let mut caps = Capabilities {
            raw,
            ..Capabilities::default()
        };

        let mut i = 0;
        while i < body.len() {
            if body[i].is_whitespace() {
                i += 1;
                continue;
            }
            let start = i;
            while i < body.len() && body[i] != '(' && body[i] != ')' && !body[i].is_whitespace() {
                i += 1;
            }
            let key: String = body[start..i]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            while i < body.len() && body[i].is_whitespace() {
                i += 1;
            }
            if i < body.len() && body[i] == '(' {
                let (value, next) = read_group(&body, i + 1);
                i = next;
                match key.as_str() {
                    "vcp" => parse_vcp(&value, &mut caps.vcp),
                    "model" => caps.model = Some(value.trim().to_string()),
                    "mccs_ver" => caps.mccs_ver = Some(value.trim().to_string()),
                    _ => {}
                }
            } else if i == start {
                // Stray ')' or similar.
                i += 1;
            }
        }
        Ok(caps)
    }

    /// Values the monitor lists for VCP 0x60 (input source).
    pub fn input_sources(&self) -> &[u16] {
        self.vcp
            .get(&VCP_INPUT_SOURCE)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

/// Reads a parenthesised group. `start` is the index just after the opening
/// `(`. Returns the content and the index after the closing `)`. A missing
/// closing parenthesis is tolerated (the rest of the input is the content).
fn read_group(chars: &[char], start: usize) -> (String, usize) {
    let mut depth = 1;
    let mut out = String::new();
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            '(' => {
                depth += 1;
                out.push('(');
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return (out, i + 1);
                }
                out.push(')');
            }
            c => out.push(c),
        }
        i += 1;
    }
    (out, chars.len())
}

/// Reads a run of hex digits. Returns the parsed value (only when the run is
/// within the field's width) and the index after the run.
fn read_hex(chars: &[char], start: usize, width: usize) -> Option<(Option<u16>, usize)> {
    let mut j = start;
    while j < chars.len() && chars[j].is_ascii_hexdigit() {
        j += 1;
    }
    if j == start {
        return None;
    }
    let text: String = chars[start..j].iter().collect();
    let value = if text.len() <= width {
        u16::from_str_radix(&text, 16).ok()
    } else {
        None
    };
    Some((value, j))
}

fn parse_vcp(content: &str, out: &mut BTreeMap<u8, Vec<u16>>) {
    let c: Vec<char> = content.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
        } else if c[i] == '(' {
            // Orphan group without a feature code: skip it.
            i = read_group(&c, i + 1).1;
        } else if let Some((code, next)) = read_hex(&c, i, 2) {
            i = next;
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            let mut values = Vec::new();
            if i < c.len() && c[i] == '(' {
                let (inner, after) = read_group(&c, i + 1);
                i = after;
                values = parse_hex_list(&inner);
            }
            if let Some(code) = code {
                out.insert(code as u8, values);
            }
        } else {
            i += 1;
        }
    }
}

fn parse_hex_list(content: &str) -> Vec<u16> {
    let c: Vec<char> = content.chars().collect();
    let mut values = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '(' {
            i = read_group(&c, i + 1).1;
        } else if let Some((value, next)) = read_hex(&c, i, 4) {
            i = next;
            if let Some(v) = value {
                values.push(v);
            }
        } else {
            i += 1;
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "(prot(monitor)type(LCD)model(XYZ)cmds(01 02 03 07)\
                          vcp(02 04 60(0F 11 12) 62 D6(01 04))mccs_ver(2.1))";

    #[test]
    fn parses_regular_string() {
        let caps = Capabilities::parse(SAMPLE).unwrap();
        assert_eq!(caps.model.as_deref(), Some("XYZ"));
        assert_eq!(caps.mccs_ver.as_deref(), Some("2.1"));
        assert_eq!(caps.input_sources(), &[0x0F, 0x11, 0x12]);
        assert_eq!(caps.vcp.get(&0x02), Some(&vec![]));
        assert_eq!(caps.vcp.get(&0xD6), Some(&vec![0x01, 0x04]));
    }

    #[test]
    fn wide_values_do_not_widen_feature_codes() {
        let caps = Capabilities::parse("(vcp(60(0F 010F 0F00 FFFF 10000) 0160(12)))").unwrap();
        assert_eq!(caps.input_sources(), &[15, 271, 3840, 65535]);
        assert_eq!(caps.vcp.len(), 1);
    }

    #[test]
    fn feature_without_values() {
        let caps = Capabilities::parse("(vcp(10 12 60))").unwrap();
        assert_eq!(caps.input_sources(), &[] as &[u16]);
        assert!(caps.vcp.contains_key(&0x60));
    }

    #[test]
    fn tolerates_case_whitespace_and_nul() {
        let caps = Capabilities::parse("  ( VCP ( 60 ( 0f  11 ) ) )\0").unwrap();
        assert_eq!(caps.input_sources(), &[0x0F, 0x11]);
    }

    #[test]
    fn tolerates_truncated_string() {
        let caps = Capabilities::parse("(prot(monitor)vcp(02 60(0F 11").unwrap();
        assert_eq!(caps.input_sources(), &[0x0F, 0x11]);
    }

    #[test]
    fn tolerates_missing_outer_parens() {
        let caps = Capabilities::parse("model(ABC)vcp(60(11 12))").unwrap();
        assert_eq!(caps.model.as_deref(), Some("ABC"));
        assert_eq!(caps.input_sources(), &[0x11, 0x12]);
    }

    #[test]
    fn nested_sub_values_are_skipped() {
        let caps = Capabilities::parse("(vcp(E0(01(02 03) 04) 60(11)))").unwrap();
        assert_eq!(caps.vcp.get(&0xE0), Some(&vec![0x01, 0x04]));
        assert_eq!(caps.input_sources(), &[0x11]);
    }

    #[test]
    fn empty_is_an_error() {
        assert_eq!(Capabilities::parse("  \0"), Err(ParseError::Empty));
    }
}

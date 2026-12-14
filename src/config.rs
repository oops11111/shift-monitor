//! Versioned, validated configuration shared by the CLI and desktop app.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ddc::vcp::parse_input;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub schema: u32,
    pub notifications: bool,
    pub verify_input: bool,
    pub aliases: Vec<Alias>,
    pub hotkeys: Vec<Binding>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema: 1,
            notifications: true,
            verify_input: true,
            aliases: Vec::new(),
            hotkeys: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alias {
    pub display: String,
    pub input: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub shortcut: String,
    pub display: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toggle: Option<[String; 2]>,
}

fn validate_display(display: &str) -> Result<(), String> {
    if display.trim().is_empty() || display.trim().parse::<usize>().is_ok() {
        return Err("configuration requires a stable display ID from --list, not an index".into());
    }
    if display != display.trim() || display.chars().any(char::is_control) {
        return Err(
            "display IDs must not have surrounding whitespace or control characters".into(),
        );
    }
    Ok(())
}

fn validate_input(input: &str) -> Result<u16, String> {
    parse_input(input).ok_or_else(|| format!("unrecognised input source: {input}"))
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != 1 {
            return Err(format!("unsupported configuration schema: {}", self.schema));
        }
        let mut aliases = HashSet::new();
        for alias in &self.aliases {
            validate_display(&alias.display)?;
            let input = validate_input(&alias.input)?;
            if alias.name.trim().is_empty() || alias.name.chars().any(char::is_control) {
                return Err(
                    "alias names must be nonempty and contain no control characters".into(),
                );
            }
            if !aliases.insert((alias.display.to_ascii_lowercase(), input)) {
                return Err(format!(
                    "duplicate alias for {} / {}",
                    alias.display, alias.input
                ));
            }
        }
        let mut shortcuts = HashSet::new();
        for binding in &self.hotkeys {
            validate_display(&binding.display)?;
            let shortcut = binding.shortcut.trim();
            if shortcut.is_empty() || shortcut.chars().any(char::is_control) {
                return Err(
                    "hotkey shortcuts must be nonempty and contain no control characters".into(),
                );
            }
            let normalized: String = shortcut
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            if !shortcuts.insert(normalized) {
                return Err(format!("duplicate hotkey shortcut: {shortcut}"));
            }
            match (&binding.input, &binding.toggle) {
                (Some(input), None) => {
                    validate_input(input)?;
                }
                (None, Some([a, b])) => {
                    if validate_input(a)? == validate_input(b)? {
                        return Err("a toggle must specify two different input sources".into());
                    }
                }
                _ => return Err("each hotkey needs exactly one input or toggle action".into()),
            }
        }
        crate::desktop::validate_shortcuts(self)?;
        Ok(())
    }

    pub fn alias(&self, display: &str, input: u16) -> Option<&str> {
        self.aliases
            .iter()
            .find(|alias| {
                alias.display.eq_ignore_ascii_case(display)
                    && parse_input(&alias.input) == Some(input)
            })
            .map(|alias| alias.name.as_str())
    }
}

/// The override makes portable setups and isolated testing possible.
pub fn path() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("SHIFT_MONITOR_CONFIG") {
        if value.is_empty() {
            return Err("SHIFT_MONITOR_CONFIG must not be empty".into());
        }
        return Ok(PathBuf::from(value));
    }
    dirs::config_dir()
        .map(|dir| dir.join("shift-monitor").join("config.json"))
        .ok_or_else(|| {
            "cannot determine the configuration directory; set SHIFT_MONITOR_CONFIG".into()
        })
}

pub fn load() -> Result<Config, String> {
    let path = path()?;
    match std::fs::read(&path) {
        Ok(bytes) => decode(&bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

fn decode(bytes: &[u8]) -> Result<Config, String> {
    let config: Config = serde_json::from_slice(bytes)
        .map_err(|error| format!("invalid configuration JSON: {error}"))?;
    config.validate()?;
    Ok(config)
}

pub fn load_from(path: &Path) -> Result<Config, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    decode(&bytes)
}

pub fn save(config: &Config) -> Result<(), String> {
    save_to(config, &path()?)
}

/// Write beside the destination and atomically replace it only after validation.
pub fn save_to(config: &Config, path: &Path) -> Result<(), String> {
    config.validate()?;
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|error| format!("cannot create temporary configuration: {error}"))?;
    serde_json::to_writer_pretty(temp.as_file_mut(), config).map_err(|error| error.to_string())?;
    temp.write_all(b"\n").map_err(|error| error.to_string())?;
    temp.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temp.persist(path)
        .map_err(|error| format!("cannot replace {}: {error}", path.display()))?;
    Ok(())
}

pub fn import(source: &Path) -> Result<(), String> {
    save(&load_from(source)?)
}

pub fn export(destination: &Path) -> Result<(), String> {
    save_to(&load()?, destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Config {
        Config {
            aliases: vec![Alias {
                display: "DEL-1234-5678".into(),
                input: "hdmi1".into(),
                name: "Work laptop".into(),
            }],
            hotkeys: vec![Binding {
                shortcut: "Ctrl+Alt+KeyM".into(),
                display: "DEL-1234-5678".into(),
                input: None,
                toggle: Some(["hdmi1".into(), "dp1".into()]),
            }],
            ..Config::default()
        }
    }

    #[test]
    fn persists_and_replaces_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        save_to(&example(), &path).unwrap();
        assert_eq!(load_from(&path).unwrap(), example());
        assert_eq!(example().alias("del-1234-5678", 0x11), Some("Work laptop"));
        save_to(&Config::default(), &path).unwrap();
        assert_eq!(load_from(&path).unwrap(), Config::default());
    }

    #[test]
    fn rejects_invalid_schema_unknown_fields_and_unstable_ids() {
        assert!(decode(br#"{"schema":2}"#).is_err());
        assert!(decode(br#"{"schema":1,"typo":true}"#).is_err());
        let mut config = example();
        config.aliases[0].display = "1".into();
        assert!(config.validate().is_err());
        config.aliases[0].display = "   ".into();
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_ambiguous_actions_and_semantic_alias_duplicates() {
        let mut config = example();
        config.hotkeys[0].input = Some("hdmi1".into());
        assert!(config.validate().is_err());
        config.hotkeys.clear();
        let mut duplicate = config.aliases[0].clone();
        duplicate.input = "0x11".into();
        duplicate.display = duplicate.display.to_lowercase();
        config.aliases.push(duplicate);
        assert!(config.validate().is_err());
    }

    #[test]
    fn invalid_update_preserves_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        save_to(&example(), &path).unwrap();
        let mut invalid = example();
        invalid.schema = 99;
        assert!(save_to(&invalid, &path).is_err());
        assert_eq!(load_from(&path).unwrap(), example());
    }

    #[test]
    fn rejects_duplicate_shortcuts_and_ineffective_toggles() {
        let mut config = example();
        let mut duplicate = config.hotkeys[0].clone();
        duplicate.shortcut = "ctrl + alt + keym".into();
        config.hotkeys.push(duplicate);
        assert!(config.validate().is_err());
        config.hotkeys.pop();
        config.hotkeys[0].toggle = Some(["hdmi1".into(), "0x11".into()]);
        assert!(config.validate().is_err());
        config.hotkeys[0].toggle = None;
        assert!(config.validate().is_err());
    }
}

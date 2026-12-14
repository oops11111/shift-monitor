//! Command-line interface (std-only argument parsing).

use crate::ddc::controller::{resolve_display, set_input_verified, DisplayController, DisplayId};
use crate::ddc::error::DdcError;
use crate::ddc::vcp::{self, describe_input, format_value, input_name};
use crate::platform;

pub const USAGE: &str = "\
shift-monitor - switch monitor input sources over DDC/CI

USAGE:
  shift-monitor --list [--json]
  shift-monitor --display <N|ID> --get
  shift-monitor --display <N|ID> --input <0xNN|name>
  shift-monitor --display <N|ID> --toggle <A,B>
  shift-monitor --version
  shift-monitor --tray
  shift-monitor --config-path
  shift-monitor --config-import <file>
  shift-monitor --config-export <file>
  shift-monitor --autostart <enable|disable|status>

EXAMPLES:
  shift-monitor --list
  shift-monitor --display 1 --input 0x11
  shift-monitor --display 1 --input hdmi1
  shift-monitor --display DEL-A0B3-3F2C --toggle hdmi1,dp1

EXIT CODES:
  0 ok   1 internal error   2 DDC/CI unsupported
  3 bad arguments   4 display not found   5 timeout";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    List { json: bool },
    Get { display: String },
    Input { display: String, value: u8 },
    Toggle { display: String, a: u8, b: u8 },
    Version,
    Help,
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let mut list = false;
    let mut json = false;
    let mut get = false;
    let mut display: Option<String> = None;
    let mut input: Option<u8> = None;
    let mut toggle: Option<(u8, u8)> = None;

    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--version" | "-V" => return Ok(Command::Version),
            "--help" | "-h" => return Ok(Command::Help),
            "--list" => list = true,
            "--json" => json = true,
            "--get" => get = true,
            "--display" => {
                display = Some(it.next().ok_or("--display needs a value")?.clone());
            }
            "--input" => {
                let v = it.next().ok_or("--input needs a value")?;
                input = Some(
                    vcp::parse_input(v).ok_or_else(|| format!("unrecognised input source: {v}"))?,
                );
            }
            "--toggle" => {
                let v = it.next().ok_or("--toggle needs a value like 0x11,0x0F")?;
                let (a, b) = v.split_once(',').ok_or_else(|| {
                    format!("--toggle expects two inputs separated by a comma: {v}")
                })?;
                let a =
                    vcp::parse_input(a).ok_or_else(|| format!("unrecognised input source: {a}"))?;
                let b =
                    vcp::parse_input(b).ok_or_else(|| format!("unrecognised input source: {b}"))?;
                toggle = Some((a, b));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let actions = u8::from(get) + u8::from(input.is_some()) + u8::from(toggle.is_some());
    if list {
        if actions > 0 || display.is_some() {
            return Err("--list cannot be combined with other actions".to_string());
        }
        return Ok(Command::List { json });
    }
    if json {
        return Err("--json only applies to --list".to_string());
    }
    if actions == 0 {
        return Err("no action given (use --list, --get, --input or --toggle)".to_string());
    }
    if actions > 1 {
        return Err("choose only one of --get, --input and --toggle".to_string());
    }
    let display = display.ok_or("--display is required for this action")?;
    if get {
        Ok(Command::Get { display })
    } else if let Some(value) = input {
        Ok(Command::Input { display, value })
    } else if let Some((a, b)) = toggle {
        Ok(Command::Toggle { display, a, b })
    } else {
        Err("no action given".to_string())
    }
}

struct Failure {
    code: i32,
    msg: String,
}

impl From<DdcError> for Failure {
    fn from(e: DdcError) -> Failure {
        Failure {
            code: e.exit_code(),
            msg: e.to_string(),
        }
    }
}

/// Runs the CLI and returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let desktop_result = if args.is_empty() || args == ["--tray"] {
        Some(crate::desktop::run())
    } else if args == ["--config-path"] {
        Some(crate::config::path().map(|path| println!("{}", path.display())))
    } else if args.first().is_some_and(|s| {
        matches!(
            s.as_str(),
            "--config-import" | "--config-export" | "--autostart"
        )
    }) {
        if args.len() != 2 {
            eprintln!("error: {} needs exactly one value", args[0]);
            return 3;
        }
        if args[0] == "--autostart" && !matches!(args[1].as_str(), "enable" | "disable" | "status")
        {
            eprintln!("error: --autostart expects enable, disable or status");
            return 3;
        }
        Some(match args[0].as_str() {
            "--config-import" => crate::config::import(std::path::Path::new(&args[1])),
            "--config-export" => crate::config::export(std::path::Path::new(&args[1])),
            _ => crate::desktop::autostart(&args[1]),
        })
    } else {
        None
    };
    if let Some(result) = desktop_result {
        return match result {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        };
    }
    let command = match parse(args) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("error: {msg}\n\n{USAGE}");
            return 3;
        }
    };
    match command {
        Command::Help => {
            println!("{USAGE}");
            0
        }
        Command::Version => {
            println!("shift-monitor {}", env!("CARGO_PKG_VERSION"));
            0
        }
        other => {
            let controller = platform::make_controller();
            match execute(&*controller, other) {
                Ok(()) => 0,
                Err(f) => {
                    eprintln!("error: {}", f.msg);
                    f.code
                }
            }
        }
    }
}

fn find(ctrl: &dyn DisplayController, selector: &str) -> Result<DisplayId, Failure> {
    let displays = ctrl.enumerate()?;
    resolve_display(&displays, selector)
        .map(|d| d.id.clone())
        .ok_or_else(|| Failure {
            code: 4,
            msg: format!("display not found: {selector}"),
        })
}

fn execute(ctrl: &dyn DisplayController, command: Command) -> Result<(), Failure> {
    match command {
        Command::List { json } => list(ctrl, json),
        Command::Get { display } => {
            let id = find(ctrl, &display)?;
            println!("{}", format_value(ctrl.get_input(&id)?));
            Ok(())
        }
        Command::Input { display, value } => {
            let id = find(ctrl, &display)?;
            set_input_verified(ctrl, &id, value)?;
            Ok(())
        }
        Command::Toggle { display, a, b } => {
            let id = find(ctrl, &display)?;
            let current = ctrl.get_input(&id)?;
            let target = if current == a { b } else { a };
            set_input_verified(ctrl, &id, target)?;
            Ok(())
        }
        Command::Help | Command::Version => Ok(()),
    }
}

struct Row {
    index: usize,
    id: String,
    name: String,
    current: Option<u8>,
    inputs: Vec<u8>,
}

fn list(ctrl: &dyn DisplayController, json: bool) -> Result<(), Failure> {
    let config = crate::config::load().map_err(|msg| Failure { code: 1, msg })?;
    let displays = ctrl.enumerate()?;
    let rows: Vec<Row> = displays
        .iter()
        .map(|d| Row {
            index: d.index,
            id: d.id.0.clone(),
            name: d.name.clone(),
            current: ctrl.get_input(&d.id).ok(),
            inputs: ctrl
                .capabilities(&d.id)
                .map(|c| c.input_sources().to_vec())
                .unwrap_or_default(),
        })
        .collect();
    if json {
        println!("{}", list_json_with_config(&rows, &config));
    } else if rows.is_empty() {
        println!("no external displays found");
    } else {
        for r in &rows {
            println!("{}  {}  [{}]", r.index, r.name, r.id);
            match r.current {
                Some(v) => println!("   current: {}", describe_input(v)),
                None => println!("   current: unknown"),
            }
            if r.inputs.is_empty() {
                println!("   inputs:  unknown (capabilities unavailable)");
            } else {
                let names: Vec<String> = r
                    .inputs
                    .iter()
                    .map(|&v| {
                        config
                            .alias(&r.id, v)
                            .map(|alias| format!("{alias} ({})", describe_input(v)))
                            .unwrap_or_else(|| describe_input(v))
                    })
                    .collect();
                println!("   inputs:  {}", names.join(", "));
            }
        }
    }
    Ok(())
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
fn list_json(rows: &[Row]) -> String {
    list_json_with_config(rows, &crate::config::Config::default())
}

fn list_json_with_config(rows: &[Row], config: &crate::config::Config) -> String {
    let displays: Vec<String> = rows
        .iter()
        .map(|r| {
            let current = match r.current {
                Some(v) => json_str(&format_value(v)),
                None => "null".to_string(),
            };
            let inputs: Vec<String> = r
                .inputs
                .iter()
                .map(|&v| {
                    let name = input_name(v)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("Input {}", format_value(v)));
                    format!(
                        "{{\"value\":{},\"name\":{},\"alias\":{}}}",
                        json_str(&format_value(v)),
                        json_str(&name),
                        config
                            .alias(&r.id, v)
                            .map(json_str)
                            .unwrap_or_else(|| "null".into())
                    )
                })
                .collect();
            format!(
                "{{\"index\":{},\"id\":{},\"name\":{},\"current\":{},\"inputs\":[{}]}}",
                r.index,
                json_str(&r.id),
                json_str(&r.name),
                current,
                inputs.join(",")
            )
        })
        .collect();
    format!("{{\"schema\":1,\"displays\":[{}]}}", displays.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_list() {
        assert_eq!(parse(&args(&["--list"])), Ok(Command::List { json: false }));
        assert_eq!(
            parse(&args(&["--list", "--json"])),
            Ok(Command::List { json: true })
        );
    }

    #[test]
    fn parses_actions() {
        assert_eq!(
            parse(&args(&["--display", "1", "--input", "0x11"])),
            Ok(Command::Input {
                display: "1".into(),
                value: 0x11
            })
        );
        assert_eq!(
            parse(&args(&["--display", "2", "--get"])),
            Ok(Command::Get {
                display: "2".into()
            })
        );
        assert_eq!(
            parse(&args(&["--display", "1", "--toggle", "hdmi1,dp1"])),
            Ok(Command::Toggle {
                display: "1".into(),
                a: 0x11,
                b: 0x0F
            })
        );
    }

    #[test]
    fn rejects_bad_combinations() {
        assert!(parse(&args(&["--input", "0x11"])).is_err());
        assert!(parse(&args(&["--display", "1"])).is_err());
        assert!(parse(&args(&["--display", "1", "--get", "--input", "1"])).is_err());
        assert!(parse(&args(&["--list", "--get"])).is_err());
        assert!(parse(&args(&["--json"])).is_err());
        assert!(parse(&args(&["--display", "1", "--input", "banana"])).is_err());
        assert!(parse(&args(&["--toggle", "0x11"])).is_err());
        assert!(parse(&args(&["--wat"])).is_err());
    }

    #[test]
    fn version_and_help_win() {
        assert_eq!(parse(&args(&["--version"])), Ok(Command::Version));
        assert_eq!(parse(&args(&["--list", "--help"])), Ok(Command::Help));
    }

    #[test]
    fn json_output_shape() {
        let rows = vec![Row {
            index: 1,
            id: "DEL-A0B3-3F2C".into(),
            name: "DELL \"X\"".into(),
            current: Some(0x11),
            inputs: vec![0x0F, 0x11, 0x99],
        }];
        let json = list_json(&rows);
        assert!(json.starts_with("{\"schema\":1,\"displays\":[{\"index\":1,"));
        assert!(json.contains("\"name\":\"DELL \\\"X\\\"\""));
        assert!(json.contains("\"current\":\"0x11\""));
        assert!(json.contains("{\"value\":\"0x0F\",\"name\":\"DisplayPort-1\",\"alias\":null}"));
        assert!(json.contains("\"name\":\"Input 0x99\""));
    }
}

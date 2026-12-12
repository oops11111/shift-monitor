# Shift Monitor

Switch your monitor's input source (HDMI / DisplayPort / USB-C) from software instead of the OSD buttons, using DDC/CI (VCP feature `0x60`).
用软件代替显示器物理按键切换输入源（基于 DDC/CI，VCP `0x60`）。

## Status / 进度

| Milestone | Scope | State |
|---|---|---|
| M1 | `ddc` core: trait, VCP table, Capabilities parser, EDID parser | done (needs first compile) |
| M2 | Windows backend (dxva2) + CLI | done (needs first compile) |
| M3 | macOS (Apple Silicon + Intel) | planned |
| M4 | Tray / menu bar, notifications, aliases | planned |
| M5 | Global hotkeys, autostart, config import/export | planned |

On macOS and Linux the binary currently builds but reports the platform as not implemented.

## CLI

```
shift-monitor --list [--json]
shift-monitor --display <N|ID> --get
shift-monitor --display <N|ID> --input <0xNN|name>     # e.g. 0x11, hdmi1, dp1, usbc
shift-monitor --display <N|ID> --toggle <A,B>          # e.g. 0x11,0x0F
shift-monitor --version
```

Exit codes: 0 ok, 1 internal error, 2 DDC/CI unsupported, 3 bad arguments, 4 display not found, 5 timeout.

If a monitor does not respond, check that DDC/CI is enabled in its OSD menu and that the cable/dock passes DDC through (DisplayLink docks usually do not).

## Build

```
cargo build --release
cargo test
```

No external crates are required.

## License

Dual-licensed under MIT OR Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.

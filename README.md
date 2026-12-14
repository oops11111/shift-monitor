# Shift Monitor

Switch your monitor's input source (HDMI / DisplayPort / USB-C) from software instead of the OSD buttons, using DDC/CI (VCP feature `0x60`).
用软件代替显示器物理按键切换输入源（基于 DDC/CI，VCP `0x60`）。

## Status / 进度

| Milestone | Scope | State |
|---|---|---|
| M1 | `ddc` core: trait, VCP table, Capabilities parser, EDID parser | implemented; unit tested |
| M2 | Windows backend (dxva2) + CLI | compiled and tested; DDC hardware support varies |
| M3 | macOS (Apple Silicon + Intel) | implemented, hardware acceptance pending |
| M4 | Tray / menu bar, notifications, aliases | implemented |
| M5 | Global hotkeys, autostart, config import/export | implemented |

Windows uses the Monitor Configuration API (`dxva2`). macOS uses IOKit on Intel and IOAVService on Apple Silicon through a locally patched `ddc-macos` transport. Linux builds the CLI/configuration tools but monitor control and desktop mode are unsupported.

## CLI

```
shift-monitor --list [--json]
shift-monitor --display <N|ID> --get [--raw]
shift-monitor --display <N|ID> --input <0xNN|0xNNNN|name> [--no-verify]
shift-monitor --display <N|ID> --toggle <A,B> [--no-verify]
shift-monitor --version
shift-monitor --tray                             # also the default with no arguments
shift-monitor --config-path
shift-monitor --config-export settings.json
shift-monitor --config-import settings.json
shift-monitor --autostart enable                  # opt in; uses this executable's location
shift-monitor --autostart status
shift-monitor --autostart disable
```

Exit codes: 0 ok, 1 error or unconfirmed change, 2 DDC/CI unsupported, 3 bad arguments, 4 display not found, 5 timeout.

Input values can be named (`hdmi1`, `dp1`), decimal (0–65535) or hexadecimal (one to four digits after `0x`). Use the value reported by your monitor. `--get --raw` prints both bytes, for example `0x000F`. The default output and JSON retain `0x0F` for byte values and print four digits for larger values. Comparisons, aliases and toggles use both bytes.

The app sends one write and verifies it with up to four individual reads on the same handle. A matching value confirms the change. If the display keeps reporting another input or the link disappears, the command prints a warning and exits with code 1. A real switch can interrupt the control link. Check the monitor before trying again.

Use `--no-verify` on `--input` or `--toggle` to skip readback. Exit 0 in this mode means the write was acknowledged. Hardware write errors still propagate. A toggle requires one initial input query to choose its target. For desktop mode set `"verify_input": false` in the configuration to skip verification. Older configurations default to verification enabled.

`--get --raw` 以四位十六进制显示原始输入值。`--no-verify` 仅跳过写入后的回读，退出码 0 只表示写入请求已被接受。托盘与快捷键默认验证，可在配置中设置 `"verify_input": false`。

If a monitor does not respond, check that DDC/CI is enabled in its OSD menu and that the cable/dock passes DDC through (DisplayLink docks usually do not).

## Desktop and configuration / 桌面与配置

Run `shift-monitor --tray` to show a Windows tray icon or macOS menu bar icon. Its menu lists displays and their advertised input sources, marks the current input when readable, and provides refresh and quit actions. Display operations run on a background worker. Every 30 seconds the worker checks connected displays and current inputs. It caches successfully queried input lists by display ID until disconnection. Use **Refresh displays** to re-read capabilities. A failed query keeps the last successful list and reports the problem in the tooltip. A switch updates the menu from the result without a second query. Explicit aliases remain available even when capabilities are unavailable.

Export a starting configuration, edit it, then import it:

```text
shift-monitor --config-export settings.json
shift-monitor --config-import settings.json
```

See [config.example.json](config.example.json). Replace `DEL-1234-5678` with the stable ID printed by `--list`; configuration rejects numeric display indexes because monitor ordering can change. Aliases label tray inputs and JSON listing entries. A hotkey may set one `input` or `toggle` between two inputs. Shortcut syntax uses names such as `Control+Alt+KeyM`; registration failures (for example, shortcuts used by another app) are reported at startup.

`--config-path` prints the default per-user location. Set `SHIFT_MONITOR_CONFIG` to an explicit JSON file for portable setups or isolated tests. Configuration import validates before replacing the saved file. Restart desktop mode after changing settings. Hotkeys are active only while desktop mode is running. Notifications can be disabled with `"notifications": false`; OS notification settings may also suppress them.

Autostart is off by default and changes only through `--autostart enable` / `disable`. On Windows registration is strictly in the current user's Run key; system-wide entries and Windows Startup Apps overrides are never changed. If Windows Startup Apps has disabled the app, registration alone does not override that decision. Put the executable in its final location before enabling it; if you move it, disable and enable autostart again. Autostart uses the normal per-user configuration; a temporary shell environment override is not installed as a persistent setting.

## Platform verification / 平台验证

macOS uses private Apple CoreDisplay/IOAVService interfaces, so compatibility can change with macOS releases and connection type. Only active external displays with an accessible DDC service are enumerated; built-in panels and mirrored secondary displays may be absent. Intel and ARM builds in CI do not establish real-device compatibility. See [DEVELOPMENT.md](DEVELOPMENT.md) for acceptance gates and recorded evidence, and [vendor/ddc-macos/PATCHES.md](vendor/ddc-macos/PATCHES.md) for transport fixes and attribution.

On Windows, `S19B150` reported input reads as unsupported. On `VX2758-2K-PRO-6`, reading HDMI-1 worked but Windows acknowledged input changes that the monitor did not confirm.

To check an input from a second Windows PC, build [ReadInput.cs](scripts/ReadInput.cs) in PowerShell from the repository root. Only the resulting `ReadInput.exe` needs to travel to the second PC.

```powershell
New-Item -ItemType Directory -Force target | Out-Null
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /optimize+ /r:System.Management.dll /out:target\ReadInput.exe scripts\ReadInput.cs
```

Select the second PC using the monitor buttons. Once its desktop is visible, double-click the probe on that PC. It reads VCP `0x60` three times per display, shows the advertised input codes, and saves `input-*.txt` beside the executable if writable. It sends no settings changes. Windows connector details appear separately, since the order of Windows connections can differ from the DDC display order. Read the current code from the relevant monitor's VCP lines.

`cargo test` includes native menu and event-loop lifecycle acceptance on Windows/macOS using a mock display controller; it does not send monitor input commands. For real macOS device evidence use [the macOS acceptance checklist](docs/MACOS-ACCEPTANCE.md) and `bash scripts/macos-acceptance.sh`. It is read-only by default. On Windows, `scripts/windows-autostart-acceptance.ps1` is an explicit opt-in registration test: it temporarily changes only this app's current-user Run value, launches the validated command and restores the original value. It checks that machine-wide entries and Windows Startup Apps overrides remain unchanged. Neither automated test proves a physical mouse click, notification visibility, actual sign-in launch or hardware input switching.

## Build

```
cargo build --release
cargo test
```

Rust stable is required. Native desktop dependencies are enabled only on Windows and macOS; macOS builds require Xcode Command Line Tools and the system frameworks. Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` before submitting changes.

## License

Dual-licensed under MIT OR Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.

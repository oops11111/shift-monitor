# M3–M5 delivery plan

Base: `main` at `5ec6c29`. Integration branch: `feat/m3-m5`.
Acceptance source: README milestones M3, M4, M5 and the user's request to implement all three.

## M3 — macOS DDC/CI

- Scope: external display enumeration and stable IDs, input read/write, capabilities on Intel and Apple Silicon. Preserve the existing controller interface and Windows behavior.
- Dependencies: platform APIs; Apple Silicon private interfaces must be isolated and documented.
- Deliverables: macOS backend, transport/parser tests where practical, platform limitations.
- Verification: formatting, Clippy with warnings denied, tests and release builds on native ARM and Intel macOS CI runners.
- Hardware gate: enumerate and read a real monitor on each architecture; only perform input switching with an available return path. CI cannot establish hardware compatibility.

## M4 — desktop controls

- Scope: Windows tray and macOS menu bar, monitor/input selection, refresh, notifications and input aliases. Keep slow monitor operations off the UI thread.
- Dependencies: controller API and shared validated configuration.
- Deliverables: tray lifecycle and menus, asynchronous action handling, aliases and documented invocation.
- Verification: Windows local build/tests and desktop smoke check; macOS native CI builds. Real desktop menu interaction is a separate acceptance gate.

## M5 — shortcuts and persistence

- Scope: global shortcuts, opt-in per-user autostart, versioned configuration import/export with validation. Never enable autostart just by launching or testing the app.
- Dependencies: M4 event loop/configuration; resolve actions by stable display ID where possible.
- Deliverables: shortcuts and cleanup, platform startup integration, configuration commands and example.
- Verification: meaningful configuration/action tests, invalid/duplicate input rejection and import/export round trips in temporary directories. Regular Cargo tests do not change startup registration. Explicit opt-in startup acceptance snapshots and restores this app's current-user Run entry while checking system entries and startup overrides remain unchanged.

## Integration and acceptance

- Use the dedicated branch and a reviewable PR targeting `main`.
- Required local commands: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`.
- CI matrix: Windows, macOS ARM, macOS Intel and Ubuntu (CLI fallback).
- Replace retired `macos-13` runner with `macos-15-intel` (GitHub runner documentation).
- Review diffs and CI failures before merge; do not claim hardware acceptance from successful builds.
- Stop on missing platform access only for the affected hardware gate; continue implementation and automated verification.
- Preserve existing M1/M2 CLI compatibility and report known device limitations.

## Baseline evidence

- Windows local build, Clippy and 19 unit tests passed before M3–M5.
- Physical monitor: `S19B150`, `SAM-08A2-C400`; enumeration works but input read reports DDC/CI unsupported (exit 2).
- Initial CI passed Windows, macOS ARM and Ubuntu; obsolete `macos-13` job remained queued.
- macOS hardware is not available on the local Windows machine.

## Implementation evidence

- M3 backend: `2a4d036`; subsequent transport ownership/hotplug fixes: `883e169`, `d8d51c3`.
- M4/M5 desktop/configuration: `b1dec60`; autostart argument validation: `4f499a1`.
- Local Windows formatting, strict Clippy, 27 unit tests and 4 process-level integration tests passed.
- Windows release build passed; release `--list --json` preserved the existing schema and detected the Samsung monitor. `--autostart status` returned `disabled`.
- Resident process startup passed without stderr. A second instance using the same configuration was rejected with exit 1. Only the smoke-test process was stopped afterward.
- Available computer-use tooling exposes normal windows but not the system tray/taskbar, so menu clicking, notifications and graceful quit remain manual desktop checks.
- Isolated macOS backend Clippy checks passed for both `aarch64-apple-darwin` and `x86_64-apple-darwin`; complete native builds/tests are tracked by [PR #1](https://github.com/oops11111/shift-monitor/pull/1).
- Linux all-target cross-Clippy passed after excluding native-only action code from unsupported targets.
- At the initial implementation handoff, hardware acceptance was pending and autostart registration had not been changed. Continued acceptance below records the later explicit, restored startup test.

## Continued acceptance (after the initial implementation)

The user requested completing the remaining work and confirmed that only Windows is available; no Mac testing device or remote test entry is available.

- [x] Native menu API acceptance: advertised inputs, current marker, alias fallback, stable-ID action mapping, other-display isolation and disabled unavailable states.
- [x] Real resident tray/event-loop startup, Refresh dispatch, disconnected-display error recovery, Quit dispatch and worker/controller cleanup. Test display controllers never send hardware writes. A watchdog makes hangs fail.
- [x] Fix Windows startup scope: registration/status/removal use only HKCU, never HKLM. Windows Startup Apps overrides are read-only.
- [x] Explicit local Windows startup round trip: status `disabled` → enable → status `enabled` → registered-command resident launch → disable → status `disabled`. Before/after snapshots of this app's HKCU/HKLM Run and StartupApproved entries match. Original state restored, test process stopped. Evidence is in ignored `target/autostart-acceptance/`.
- [x] Windows strict Clippy, 29 unit tests, 4 CLI process tests and main-thread native acceptance executable passed locally.
- [x] Actual Windows global hotkey registration, competing-manager conflict rejection, unregister/takeover and resource-release/re-registration passed for spare Ctrl+Alt+F24. This does not simulate a physical keypress.
- [x] Supply read-only macOS evidence script and [manual device checklist](docs/MACOS-ACCEPTANCE.md), with non-macOS host guard and syntax validation.
- [x] Four-platform native CI after adding the acceptance harness and OS hotkey tests: [run 48952673644](https://github.com/oops11111/shift-monitor/actions/runs/48952673644), commit `53209e3`. Windows, ARM macOS, Intel macOS and Linux formatting, strict Clippy, tests and release builds passed. Linux explicitly skips native desktop acceptance.
- [ ] Physical Windows tray clicks, shortcut press and visible notification: isolated resident process offered to the user for manual verification; pending results.
- [ ] Actual Windows sign-in/reboot launch. Registration and its command were tested; no sign-out/reboot performed.
- [ ] Actual display input switching on a DDC/CI-capable monitor with a known return path. See the VX2758 investigation below.
- [ ] Intel and Apple Silicon macOS real monitor, menu bar, hotkey, notification and autostart acceptance. Blocked by unavailable Mac hardware, not satisfied by CI or mock tests.

## VX2758 input-switch investigation — 2026-12-14

- EDID name `VX2758-2K-PRO`. Raw capabilities identify `VX2758-2K-PRO-6` and advertise `60(11 12 0F)`.
- Reading input succeeds (`0x11`, HDMI-1). Both HDMI-2 (`0x12`) and DP (`0x0F`) writes return success from Windows but subsequent reads still return HDMI-1.
- User confirms physical OSD input selection works and DDC/CI is enabled; Auto Detect was then disabled. The normal Windows path still did not confirm DP switching.
- Normal desktop permissions reproduce the result. An independent C# P/Invoke probe also reproduces it while the tray process is stopped and one physical handle is kept open, reducing suspicion of the Rust wrapper and tray concurrency.
- A further independent write with no DDC traffic for 8 seconds afterward still reads back HDMI-1; simply delaying readback did not resolve it. The tray process was restored afterward.
- NVIDIA's public I2C path was separately mapped to the active GDI display/GPU/output and validated with raw DDC reply checksum. A standard DP packet (`51 84 03 60 00 0F D7`) returned NVAPI success, but readback remained HDMI-1. No production NVIDIA fallback was added because this experiment did not fix switching.
- During the user's physical DP/HDMI round trip, the read-only NVIDIA log recorded a period of DDC null replies (`6E 80 BE`) and some invalid input replies, followed by valid HDMI-1 replies again. No valid DP current-value reply was captured from the HDMI path; this does not establish a different DP input code. The watcher was stopped and the tray restored after the user reported completion.
- NVIDIA reports only output mask `0x200` connected/active on this GPU. Windows reports HDMI. The read-only [Windows probe](scripts/ReadInput.cs) confirmed HDMI and three raw `0x0011` replies on this PC. The DP-connected Windows 11 PC still needs to supply a reading with DP selected.
- Some independent readbacks return `0xC0262589` (`ERROR_GRAPHICS_DDCCI_INVALID_MESSAGE_COMMAND`). This establishes a protocol reply problem, not its underlying cause. The connection/driver/firmware path remains under investigation.
- Local fix: CLI and desktop writes now wait for input readback before reporting success. Missing readback is reported as unconfirmed, since switching can itself break the control connection. Commands are not repeatedly rewritten to force a switch.
- Local fix: Windows errors retain their actual classification and protocol codes instead of classifying the whole graphics-error range as unsupported.
- Strict Clippy and regression tests cover ignored writes, delayed confirmation, lost control links, rejected writes and native error classification. Actual DP switching remains unresolved; no undocumented VCP values or unrelated monitor settings were written.

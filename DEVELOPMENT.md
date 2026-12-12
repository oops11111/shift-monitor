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
- Verification: meaningful configuration/action tests, invalid/duplicate input rejection, import/export round trip in temporary directories, no local startup changes during automated tests.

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
- Hardware acceptance is pending: no macOS device is available, and the local monitor's DDC/CI input control is unavailable. Autostart registration was not changed during development.

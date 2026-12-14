# macOS device acceptance

Status: **pending real Intel and Apple Silicon Mac runs**. Compilation, CI and
cross-target Clippy establish code checks; they do not establish display control
or native desktop behavior. The development machine is Windows and cannot
complete this checklist.

## Capture read-only evidence

Use a real Mac with Xcode Command Line Tools, Rust stable/Cargo, Git and a
connected external display. The script uses macOS Bash and system utilities;
Python, jq and Homebrew are not required. Network access may be needed to fetch
Cargo dependencies. Enable DDC/CI in the monitor OSD. Record the monitor model,
cable, adapter/dock, macOS version and Mac model alongside the logs.

From the repository, run:

```bash
bash scripts/macos-acceptance.sh
# Probe additional displays, or use stable IDs obtained from --list:
bash scripts/macos-acceptance.sh 1 2
```

The script runs formatting, Clippy, tests, release build, `--version`, `--list`,
`--list --json` and `--display SELECTOR --get`. It writes private evidence to a
new temporary directory and prints its location. It uses an isolated config
path, changes no monitor input and changes no login items. Cargo's native
acceptance test briefly creates a tray with mock displays, exercises application
events and exits; it does not launch the production tray or send hardware writes.
Cargo creates build/cache files. Each command has separate stdout/stderr
files and its original exit code in `results.tsv`; selector mappings are in
`selectors.tsv`. Metadata records commit, dirty state, toolchain, OS, process
architecture and Rosetta status. Review paths and device identifiers before
sharing logs.

Script exit codes: `0` read-only commands passed, `1` build/check failure, `2`
device probe failure, `3` host is not macOS. A zero exit does **not** accept input
switching, desktop features or every connected display. Verify expected displays
appear in JSON and supply each selector explicitly. `--list` itself can succeed
while `current` is null or capabilities are unavailable. Application exit codes
remain recorded unchanged: `2` unsupported DDC/CI, `4` missing display, `5`
timeout, with `1` internal/protocol errors and `3` invalid arguments.

Run natively on each architecture. On Apple Silicon check `machine_arch=arm64`
and that Rosetta translation is absent/zero; running an Intel binary under
Rosetta does not substitute for a physical Intel Mac. If a Cargo configuration
sets a different target or custom output layout, run the equivalent commands
with the correct binary path and record that change.

## Optional input switching: operator-controlled

Only proceed when an operator knows the current input, the target port is
connected, and the monitor OSD or another accessible host provides a return
path. Record `--get` output and the stable display ID first. These are examples
to edit and run individually; the acceptance script never runs them:

```bash
./target/release/shift-monitor --display ACTUAL-STABLE-ID --get
./target/release/shift-monitor --display ACTUAL-STABLE-ID --input hdmi1
# After restoring access, confirm and restore the recorded original input:
./target/release/shift-monitor --display ACTUAL-STABLE-ID --get
./target/release/shift-monitor --display ACTUAL-STABLE-ID --input ORIGINAL-INPUT
```

Record visual confirmation, command output and exit status (`echo "$?"`
immediately after each command). Input switching may disconnect the controlling
Mac's DDC path; do not rely on a subsequent software command as the only return
path. Accept `--toggle A,B` separately only after both ports and recovery work.

## Manual native desktop checklist

Use `SHIFT_MONITOR_CONFIG` with a disposable JSON file while testing aliases and
hotkeys. Start from `config.example.json`, replace placeholder IDs with actual
stable IDs, and choose supported inputs. Restart desktop mode after config edits.
Save screenshots/logs and mark each row pass/fail/pending with a reason.

| Gate | Procedure and expected evidence | Intel | Apple Silicon |
|---|---|---|---|
| Enumeration/read | JSON identity matches the physical monitor; `--get` succeeds and matches OSD | pending | pending |
| Input write/toggle | Operator observes each requested input and restores the original input | pending | pending |
| Menu bar lifecycle | `--tray` shows icon; menu opens; refresh responds; Quit removes icon; launching twice reports existing instance | pending | pending |
| Menu state | Expected external displays, current source and advertised/configured inputs appear; configured aliases label their inputs | pending | pending |
| Hotplug | Unplug/replug monitor; periodic/explicit refresh updates entries; app remains responsive | pending | pending |
| Menu switching | Choose a known supported input with recovery ready; observe result and return safely | pending | pending |
| Hotkeys | Configure unique shortcut; while another app has focus, trigger action once; observe input; verify no action after Quit | pending | pending |
| Registration conflict | Occupied shortcut produces visible startup error; release conflict and restart successfully | pending | pending |
| Notifications | With OS notifications allowed, observe action notification; set `notifications: false`, restart and verify suppression | pending | pending |
| Config round trip | Export disposable config, import valid edited config and restart; invalid import fails without replacing valid settings | pending | pending |
| Autostart opt-in | With executable in final location, record initial status; explicitly enable, log in again, verify one menu bar instance; disable and verify next login | pending | pending |

Autostart commands are explicit operator actions, outside the script:

```bash
./target/release/shift-monitor --autostart status
./target/release/shift-monitor --autostart enable
# After the login acceptance check:
./target/release/shift-monitor --autostart disable
./target/release/shift-monitor --autostart status
```

Autostart loads the normal per-user config, not the shell's temporary
`SHIFT_MONITOR_CONFIG` override. Back up existing settings before any manual test
that imports into that normal location. Restore prior autostart state and config
when finished. Leave a gate pending if notification permission, monitor/link
support, another host or login access prevents observing the expected result.

## Evidence record

For each physical Mac, attach the script directory and a completed table with:

- Commit and local changes; Mac model/chip, native architecture and OS.
- Monitor model/firmware and exact connection path; DDC/CI OSD setting.
- Read-only result and per-command exits; any unsupported/missing capability.
- Optional switching result and original-input restoration confirmation.
- Desktop gate observations and screenshots, including skipped gates/reasons.

Local validation of this artifact: Git for Windows Bash `bash -n` syntax check
and non-macOS guard run only. No macOS device evidence is inferred from those
checks. Private CoreDisplay/IOAVService compatibility and mirrored-secondary
enumeration limitations remain documented in `vendor/ddc-macos/PATCHES.md`.

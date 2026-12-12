#!/bin/bash
# Read-only device probes. No input writes or autostart changes. Cargo's native
# acceptance test briefly creates a tray with mock displays, then quits it.
set -u
set -o pipefail
umask 077

if [ "$(uname -s)" != Darwin ]; then
    printf '%s\n' 'This script requires a real macOS host; no hardware evidence was collected.' >&2
    exit 3
fi

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd) || exit 1
repo_dir=$(CDPATH= cd -- "$script_dir/.." && pwd) || exit 1
cd -- "$repo_dir" || exit 1

# Pass any number of display indexes/stable IDs. Default: the first display.
if [ "$#" -eq 0 ]; then
    set -- 1
fi
evidence=$(mktemp -d "${TMPDIR:-/tmp}/shift-monitor-macos.XXXXXX") || exit 1
printf 'Evidence directory: %s\n' "$evidence"
printf 'label\texit_code\n' > "$evidence/results.tsv"
export SHIFT_MONITOR_CONFIG="$evidence/isolated-config.json"

run_logged() {
    label=$1
    shift
    printf '\n[%s] ' "$label"
    printf '%q ' "$@"
    printf '\n'
    "$@" > "$evidence/$label.stdout.txt" 2> "$evidence/$label.stderr.txt"
    status=$?
    cat "$evidence/$label.stdout.txt"
    cat "$evidence/$label.stderr.txt" >&2
    printf 'exit_code=%s\n' "$status"
    printf '%s\t%s\n' "$label" "$status" >> "$evidence/results.tsv"
    return "$status"
}

{
    printf 'collected_utc=%s\n' "$(date -u '+%Y-%m-%dT%H:%M:%SZ')"
    printf 'repository=%s\n' "$repo_dir"
    printf 'machine_arch=%s\n' "$(uname -m)"
    /usr/bin/sw_vers
    printf 'rosetta_translation='; /usr/sbin/sysctl -in sysctl.proc_translated 2>/dev/null || printf '0 or unavailable\n'
    printf 'commit='; git rev-parse HEAD 2>/dev/null || printf 'unavailable\n'
    git status --short 2>/dev/null || true
    rustc -Vv
    cargo -V
    printf 'config_override=%s\n' "$SHIFT_MONITOR_CONFIG"
    printf '%s\n' 'Read-only run: switching, desktop UI, hotkeys, notifications and autostart are not accepted by this script.'
} > "$evidence/metadata.txt" 2>&1
cat "$evidence/metadata.txt"

checks_failed=0
run_logged format cargo fmt --check || checks_failed=1
run_logged clippy cargo clippy --locked --all-targets -- -D warnings || checks_failed=1
run_logged tests cargo test --locked || checks_failed=1
built=1
run_logged build cargo build --locked --release || { checks_failed=1; built=0; }

device_failed=0
if [ "$built" -eq 1 ]; then
    binary="$repo_dir/target/release/shift-monitor"
    # Avoid accidentally using a stale binary when CARGO_TARGET_DIR is configured.
    if [ -n "${CARGO_TARGET_DIR:-}" ]; then
        case "$CARGO_TARGET_DIR" in
            /*) binary="$CARGO_TARGET_DIR/release/shift-monitor" ;;
            *) binary="$repo_dir/$CARGO_TARGET_DIR/release/shift-monitor" ;;
        esac
    fi
    run_logged version "$binary" --version || device_failed=1
    run_logged list "$binary" --list || device_failed=1
    run_logged list-json "$binary" --list --json || device_failed=1
    index=0
    for selector in "$@"; do
        index=$((index + 1))
        printf '%s\t%s\n' "$index" "$selector" >> "$evidence/selectors.tsv"
        run_logged "get-$index" "$binary" --display "$selector" --get || device_failed=1
    done
else
    printf '%s\n' 'Build failed: no existing binary was used for hardware probes.'
fi

{
    if [ "$checks_failed" -ne 0 ]; then
        printf '%s\n' 'BUILD_OR_CHECK_FAILED'
    elif [ "$device_failed" -ne 0 ]; then
        printf '%s\n' 'DEVICE_READ_ACCEPTANCE_PENDING: inspect per-command exit codes.'
    else
        printf '%s\n' 'READ_ONLY_COMMANDS_PASSED: inspect display identity and connection details manually.'
    fi
    printf '%s\n' 'INPUT_SWITCHING_AND_DESKTOP_ACCEPTANCE_PENDING'
} | tee "$evidence/summary.txt"
printf '\nEvidence directory: %s\n' "$evidence"

if [ "$checks_failed" -ne 0 ]; then exit 1; fi
if [ "$device_failed" -ne 0 ]; then exit 2; fi
exit 0
